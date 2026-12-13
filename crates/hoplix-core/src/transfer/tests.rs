use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::{Sleep, timeout};

use super::*;
use crate::test_support::{CaseFileSystem, temporary_directory};
use crate::{BoxFuture, Entry, LocalFileSystem, Reader, Writer};

// Fakes

type Pair = (Arc<dyn FileSystem>, Arc<dyn FileSystem>);
type ListedSize = fn(u64) -> Option<u64>;

#[derive(Debug, Default)]
struct TestFileSystem {
    delay: Option<Duration>,
    failures: AtomicU32,
    refused_opens: Mutex<u32>,
    fail_after: u64,
    remote: bool,
    hashes: bool,
    wrong_hashes: Mutex<u32>,
    write_offsets: Mutex<Vec<u64>>,
    no_append: bool,
    refuses_resume: bool,
    resume_refused: AtomicBool,
    announced: Mutex<Vec<(u64, Option<SystemTime>)>>,
    stall: Option<&'static str>,
    stalled: Notify,
    listed_size: Option<ListedSize>,
    unknown_size: bool,
    strict_size: bool,
    denied: Mutex<Vec<&'static str>>,
}

impl TestFileSystem {
    fn denies(&self, path: &str) -> bool {
        self.denied
            .lock()
            .is_ok_and(|denied| denied.iter().any(|name| path.ends_with(name)))
    }
}

struct StalledReader;

// Refuses more bytes than were announced, like an upload with a fixed length.
struct StrictWriter {
    inner: Writer,
    left: u64,
}

impl AsyncWrite for StrictWriter {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        if buffer.len() as u64 > self.left {
            return Poll::Ready(Err(std::io::Error::other("more than announced")));
        }
        let written = Pin::new(&mut self.inner).poll_write(context, buffer);
        if let Poll::Ready(Ok(written)) = written {
            self.left -= written as u64;
        }
        written
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(context)
    }
}

struct TestReader {
    inner: Reader,
    delay: Option<Duration>,
    sleep: Option<Pin<Box<Sleep>>>,
    fail_after: Option<u64>,
    read: u64,
}

impl AsyncRead for TestReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if let Some(sleep) = self.sleep.as_mut() {
            if sleep.as_mut().poll(context).is_pending() {
                return Poll::Pending;
            }
            self.sleep = None;
        }
        if self.fail_after.is_some_and(|limit| self.read >= limit) {
            return Poll::Ready(Err(std::io::Error::other("connection reset")));
        }
        let mut chunk = vec![0; 1024];
        let mut limited = ReadBuf::new(&mut chunk);
        let this = &mut *self;
        match Pin::new(&mut this.inner).poll_read(context, &mut limited) {
            Poll::Ready(Ok(())) => {
                let filled = limited.filled();
                buffer.put_slice(filled);
                this.read += filled.len() as u64;
                if let Some(delay) = this.delay {
                    this.sleep = Some(Box::pin(tokio::time::sleep(delay)));
                }
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl AsyncRead for StalledReader {
    fn poll_read(
        self: Pin<&mut Self>,
        _context: &mut Context<'_>,
        _buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Poll::Pending
    }
}

impl FileSystem for TestFileSystem {
    fn is_remote(&self) -> bool {
        self.remote
    }

    fn url(&self, path: &str) -> Option<String> {
        self.remote
            .then(|| format!("sftp://demo@files.example.test/{}", path.replace('\\', "/")))
    }

    fn home(&self) -> BoxFuture<'_, Result<String>> {
        LocalFileSystem.home()
    }

    fn list(&self, path: &str) -> BoxFuture<'_, Result<Vec<Entry>>> {
        if self.denies(path) {
            let error = Error::new(ErrorKind::PermissionDenied, path);
            return Box::pin(async move { Err(error) });
        }
        let listing = LocalFileSystem.list(path);
        Box::pin(async move {
            let mut entries = listing.await?;
            for entry in entries.iter_mut().filter(|entry| !entry.is_directory()) {
                if let Some(listed_size) = self.listed_size {
                    entry.size = entry.size.and_then(listed_size);
                }
                if self.unknown_size {
                    entry.size = None;
                }
            }
            Ok(entries)
        })
    }

    fn metadata(&self, path: &str) -> BoxFuture<'_, Result<Entry>> {
        let metadata = LocalFileSystem.metadata(path);
        Box::pin(async move {
            let mut entry = metadata.await?;
            if self.unknown_size && !entry.is_directory() {
                entry.size = None;
            }
            Ok(entry)
        })
    }

    fn create_directory(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        LocalFileSystem.create_directory(path)
    }

    fn remove_file(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        LocalFileSystem.remove_file(path)
    }

    fn remove_directory(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        LocalFileSystem.remove_directory(path)
    }

    fn rename(&self, from: &str, to: &str) -> BoxFuture<'_, Result<()>> {
        LocalFileSystem.rename(from, to)
    }

    fn open_read(&self, path: &str, offset: u64) -> BoxFuture<'_, Result<Reader>> {
        if self.stall.is_some_and(|name| path.ends_with(name)) {
            self.stalled.notify_one();
            return Box::pin(async {
                let reader: Reader = Box::new(StalledReader);
                Ok(reader)
            });
        }
        let path = path.to_string();
        Box::pin(async move {
            if self.denies(&path) {
                return Err(Error::new(ErrorKind::PermissionDenied, path));
            }
            let refused = self.refused_opens.lock().is_ok_and(|mut left| {
                let refused = *left > 0;
                *left = left.saturating_sub(1);
                refused
            });
            if refused {
                return Err(Error::new(ErrorKind::ConnectionFailed, path));
            }
            let inner = LocalFileSystem.open_read(&path, offset).await?;
            let mut left = self.failures.load(Ordering::SeqCst);
            let failing = loop {
                if left == 0 {
                    break false;
                }
                match self.failures.compare_exchange_weak(
                    left,
                    left - 1,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                ) {
                    Ok(_) => break true,
                    Err(current) => left = current,
                }
            };
            let reader: Reader = Box::new(TestReader {
                inner,
                delay: self.delay,
                sleep: None,
                fail_after: failing.then_some(self.fail_after),
                read: 0,
            });
            Ok(reader)
        })
    }

    fn open_write(&self, path: &str, offset: u64) -> BoxFuture<'_, Result<Writer>> {
        if let Ok(mut offsets) = self.write_offsets.lock() {
            offsets.push(offset);
        }
        // Like an FTP server that refuses `REST` for uploads and from then on offers no resuming.
        if self.refuses_resume && offset > 0 {
            self.resume_refused.store(true, Ordering::SeqCst);
            let error = Error::new(ErrorKind::Unsupported, path);
            return Box::pin(async move { Err(error) });
        }
        LocalFileSystem.open_write(path, offset)
    }

    fn open_write_sized(
        &self,
        path: &str,
        offset: u64,
        size: u64,
        modified: Option<SystemTime>,
    ) -> BoxFuture<'_, Result<Writer>> {
        if let Ok(mut announced) = self.announced.lock() {
            announced.push((size, modified));
        }
        let writer = self.open_write(path, offset);
        Box::pin(async move {
            let inner = writer.await?;
            if !self.strict_size || size == 0 {
                return Ok(inner);
            }
            let strict: Writer = Box::new(StrictWriter { inner, left: size });
            Ok(strict)
        })
    }

    fn can_append(&self) -> bool {
        !self.no_append && !self.resume_refused.load(Ordering::SeqCst)
    }

    fn checksum_algorithms(&self) -> BoxFuture<'_, Vec<crate::HashAlgorithm>> {
        let algorithms = if self.hashes {
            vec![crate::HashAlgorithm::Sha256]
        } else {
            Vec::new()
        };
        Box::pin(async move { algorithms })
    }

    fn checksum(
        &self,
        path: &str,
        algorithm: crate::HashAlgorithm,
    ) -> BoxFuture<'_, Result<Vec<u8>>> {
        let path = path.to_string();
        Box::pin(async move {
            let wrong = self.wrong_hashes.lock().is_ok_and(|mut left| {
                let wrong = *left > 0;
                *left = left.saturating_sub(1);
                wrong
            });
            if wrong {
                return Ok(vec![0; 32]);
            }
            crate::hash_file(&LocalFileSystem, &path, algorithm).await
        })
    }

    fn join(&self, base: &str, name: &str) -> String {
        LocalFileSystem.join(base, name)
    }

    fn child(&self, base: &str, name: &str) -> Result<String> {
        LocalFileSystem.child(base, name)
    }

    fn parent(&self, path: &str) -> Option<String> {
        LocalFileSystem.parent(path)
    }
}

// Helpers

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn content(size: usize) -> Vec<u8> {
    (0..size)
        .map(|index| u8::try_from(index % 251).unwrap_or(0))
        .collect()
}

fn request(
    source: Arc<dyn FileSystem>,
    path: &Path,
    target: Arc<dyn FileSystem>,
    directory: &Path,
) -> TransferRequest {
    TransferRequest {
        source,
        source_path: text(path),
        target,
        target_directory: text(directory),
        target_name: None,
    }
}

fn local() -> Arc<dyn FileSystem> {
    Arc::new(LocalFileSystem)
}

fn start(queue: &TransferQueue) -> mpsc::UnboundedReceiver<TransferEvent> {
    let events = queue.subscribe();
    tokio::spawn(queue.clone().drive());
    events
}

async fn wait_until(
    events: &mut mpsc::UnboundedReceiver<TransferEvent>,
    mut condition: impl FnMut(&TransferEvent) -> bool,
) -> TransferEvent {
    timeout(Duration::from_secs(20), async {
        loop {
            let event = events.recv().await.expect("the queue stopped");
            if condition(&event) {
                return event;
            }
        }
    })
    .await
    .expect("timed out")
}

async fn wait_for_status(
    events: &mut mpsc::UnboundedReceiver<TransferEvent>,
    id: JobId,
    wanted: impl Fn(&JobStatus) -> bool,
) -> JobSnapshot {
    match wait_until(events, |event| {
            matches!(event, TransferEvent::Updated(snapshot) if snapshot.id == id && wanted(&snapshot.status))
        })
        .await
        {
            TransferEvent::Updated(snapshot) => snapshot,
            _ => unreachable!(),
        }
}

// Copying

#[tokio::test(flavor = "multi_thread")]
async fn folders_copy_recursively() {
    let directory = temporary_directory("transfer", "tree");
    let source = directory.join("source");
    std::fs::create_dir_all(source.join("sub/deeper")).expect("creating failed");
    std::fs::create_dir_all(source.join("empty")).expect("creating failed");
    std::fs::write(source.join("a.bin"), content(5000)).expect("writing failed");
    std::fs::write(source.join("sub/b.txt"), b"hello").expect("writing failed");
    std::fs::write(source.join("sub/deeper/c.bin"), content(300_000)).expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");

    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let id = queue.add(request(local(), &source, local(), &target));
    let done = wait_for_status(&mut events, id, |status| status.is_finished()).await;

    assert_eq!(done.status, JobStatus::Completed);
    assert!(done.is_directory);
    assert_eq!(done.files_total, Some(3));
    assert_eq!(done.files_done, 3);
    assert_eq!(done.total, Some(305_005));
    assert_eq!(done.transferred, 305_005);
    assert!((done.fraction() - 1.0).abs() < f32::EPSILON);
    let copied = target.join("source");
    assert_eq!(
        std::fs::read(copied.join("sub/deeper/c.bin")).expect("reading failed"),
        content(300_000)
    );
    assert_eq!(
        std::fs::read(copied.join("sub/b.txt")).expect("reading failed"),
        b"hello"
    );
    assert!(copied.join("empty").is_dir());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn small_files_report_progress_without_an_event_each() {
    const FILES: usize = 200;
    let directory = temporary_directory("transfer", "small-files");
    let source = directory.join("source");
    std::fs::create_dir_all(&source).expect("creating failed");
    for index in 0..FILES {
        std::fs::write(source.join(format!("{index}.txt")), b"x").expect("writing failed");
    }
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");

    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let id = queue.add(request(local(), &source, local(), &target));
    let mut updates = 0;
    let done = loop {
        if let TransferEvent::Updated(snapshot) = wait_until(&mut events, |_| true).await
            && snapshot.id == id
        {
            updates += 1;
            if snapshot.status.is_finished() {
                break snapshot;
            }
        }
    };

    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(done.files_done, FILES);
    assert_eq!(done.transferred, FILES as u64);
    assert_eq!(done.current_file, None);
    assert!(updates < FILES, "{updates} updates for {FILES} files");
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_policies_apply() {
    let directory = temporary_directory("transfer", "policies");
    let source = directory.join("data.txt");
    std::fs::write(&source, b"0123456789").expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let existing = target.join("data.txt");

    let queue = TransferQueue::default();
    let mut events = start(&queue);

    for (policy, before, after, existing_bytes) in [
        (ConflictPolicy::Skip, &b"old"[..], &b"old"[..], 10),
        (ConflictPolicy::Overwrite, b"old", b"0123456789", 0),
        (ConflictPolicy::Resume, b"0123", b"0123456789", 4),
    ] {
        std::fs::write(&existing, before).expect("writing failed");
        queue.set_policy(policy);
        let id = queue.add(request(local(), &source, local(), &target));
        let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        assert_eq!(done.status, JobStatus::Completed, "{policy:?}");
        assert_eq!(
            std::fs::read(&existing).expect("reading failed"),
            after,
            "{policy:?}"
        );
        assert_eq!(done.skipped, usize::from(policy == ConflictPolicy::Skip));
        assert_eq!(done.transferred, 10, "{policy:?}");
        assert_eq!(done.existing_bytes, existing_bytes, "{policy:?}");
    }

    queue.set_policy(ConflictPolicy::Rename);
    std::fs::write(target.join("data (1).txt"), b"taken").expect("writing failed");
    let id = queue.add(request(local(), &source, local(), &target));
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(
        std::fs::read(target.join("data (2).txt")).expect("reading failed"),
        b"0123456789"
    );
    assert!(
        done.target_path.ends_with("data (2).txt"),
        "{}",
        done.target_path
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_onto_their_source_fail_and_leave_it_intact() {
    let directory = temporary_directory("transfer", "onto-itself");
    let folder = directory.join("folder");
    std::fs::create_dir_all(&folder).expect("creating failed");
    let source = folder.join("data.txt");
    std::fs::write(&source, b"0123456789").expect("writing failed");
    let linked = directory.join("linked");
    crate::test_support::link_folder(&folder, &linked);
    let queue = TransferQueue::default();
    let mut events = start(&queue);

    let mut folders = vec![
        text(&folder),
        format!("{}{}", text(&folder), std::path::MAIN_SEPARATOR),
        text(&linked),
    ];
    if cfg!(windows) {
        folders.push(text(&folder).to_uppercase().replace('\\', "/"));
    }
    for policy in [
        ConflictPolicy::Ask,
        ConflictPolicy::Overwrite,
        ConflictPolicy::Resume,
    ] {
        for folder in &folders {
            let id = queue.add_with_policy(
                TransferRequest {
                    source: local(),
                    source_path: text(&source),
                    target: local(),
                    target_directory: folder.clone(),
                    target_name: None,
                },
                policy,
            );
            let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
            assert!(
                matches!(&done.status, JobStatus::Failed(error) if error.kind() == ErrorKind::SameFile),
                "{policy:?} into {folder}: {:?}",
                done.status
            );
            assert_eq!(
                std::fs::read(&source).expect("reading failed"),
                b"0123456789"
            );
        }
    }

    let first: Arc<dyn FileSystem> = Arc::new(TestFileSystem {
        remote: true,
        ..TestFileSystem::default()
    });
    let second: Arc<dyn FileSystem> = Arc::new(TestFileSystem {
        remote: true,
        ..TestFileSystem::default()
    });
    let id = queue.add_with_policy(
        request(first, &source, second, &folder),
        ConflictPolicy::Overwrite,
    );
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert!(
        matches!(&done.status, JobStatus::Failed(error) if error.kind() == ErrorKind::SameFile),
        "{:?}",
        done.status
    );
    assert_eq!(
        std::fs::read(&source).expect("reading failed"),
        b"0123456789"
    );

    for (policy, skipped) in [(ConflictPolicy::Skip, 1), (ConflictPolicy::Rename, 0)] {
        let id = queue.add_with_policy(request(local(), &source, local(), &folder), policy);
        let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        assert_eq!(done.status, JobStatus::Completed, "{policy:?}");
        assert_eq!(done.skipped, skipped, "{policy:?}");
    }
    assert_eq!(
        std::fs::read(&source).expect("reading failed"),
        b"0123456789"
    );
    assert_eq!(
        std::fs::read(folder.join("data (1).txt")).expect("the copy is missing"),
        b"0123456789"
    );
    LocalFileSystem
        .remove_file(&text(&linked))
        .await
        .expect("removing the link failed");
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

async fn next_conflict(events: &mut mpsc::UnboundedReceiver<TransferEvent>) -> Conflict {
    match wait_until(events, |event| matches!(event, TransferEvent::Conflict(_))).await {
        TransferEvent::Conflict(conflict) => conflict,
        _ => unreachable!(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn resuming_asks_before_it_would_replace_a_larger_file() {
    let directory = temporary_directory("transfer", "resume-larger");
    let source = directory.join("data.txt");
    std::fs::write(&source, b"0123456789").expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let existing = target.join("data.txt");
    std::fs::write(&existing, b"edited locally").expect("writing failed");
    let no_append: Arc<dyn FileSystem> = Arc::new(TestFileSystem {
        no_append: true,
        ..TestFileSystem::default()
    });
    let queue = TransferQueue::default();
    queue.set_policy(ConflictPolicy::Resume);
    let mut events = start(&queue);

    // An answer to resume that reaches the file anyway, such as one for all, skips it.
    for writer in [local(), Arc::clone(&no_append)] {
        let id = queue.add(request(local(), &source, writer, &target));
        let conflict = next_conflict(&mut events).await;
        assert_eq!(conflict.job, id);
        assert_eq!((conflict.source_size, conflict.target_size), (10, 14));
        assert!(!conflict.can_resume);
        queue.decide(id, ConflictDecision::Resume, false);
        let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        assert_eq!(done.status, JobStatus::Completed);
        assert_eq!(done.skipped, 1);
        assert_eq!(
            std::fs::read(&existing).expect("reading failed"),
            b"edited locally"
        );
    }

    let id = queue.add(request(local(), &source, local(), &target));
    next_conflict(&mut events).await;
    queue.decide(id, ConflictDecision::Overwrite, false);
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(
        std::fs::read(&existing).expect("reading failed"),
        b"0123456789"
    );
    assert_eq!(queue.policy(), ConflictPolicy::Resume);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_attempts_before_writing_never_count_the_old_file_as_copied() {
    let directory = temporary_directory("transfer", "retry-before-writing");
    let source = directory.join("data.bin");
    std::fs::write(&source, content(1000)).expect("writing failed");
    let queue = TransferQueue::default();
    queue.set_retry_policy(RetryPolicy {
        delay: Duration::from_millis(10),
        ..RetryPolicy::default()
    });
    let mut events = start(&queue);

    for (old, refused) in [(3000, 1), (400, 1), (3000, DEFAULT_RETRIES + 1)] {
        let target = directory.join(format!("target-{old}-{refused}"));
        std::fs::create_dir_all(&target).expect("creating failed");
        let existing = target.join("data.bin");
        std::fs::write(&existing, vec![b'x'; old]).expect("writing failed");
        let flaky: Arc<dyn FileSystem> = Arc::new(TestFileSystem {
            refused_opens: Mutex::new(refused),
            ..TestFileSystem::default()
        });
        let id = queue.add_with_policy(
            request(flaky, &source, local(), &target),
            ConflictPolicy::Overwrite,
        );
        let mut done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        if refused > DEFAULT_RETRIES {
            assert!(
                matches!(done.status, JobStatus::Failed(_)),
                "{:?}",
                done.status
            );
            assert_eq!(
                std::fs::read(&existing).expect("reading failed"),
                vec![b'x'; old]
            );
            let states = queue.job_states();
            let state = states.iter().find(|state| state.id == id).expect("state");
            assert!(state.resume.partial.is_empty(), "{:?}", state.resume);
            queue.retry(id);
            done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        }
        assert_eq!(done.status, JobStatus::Completed, "{old} bytes before");
        assert_eq!(done.existing_bytes, 0, "{old} bytes before");
        assert_eq!(
            std::fs::read(&existing).expect("reading failed"),
            content(1000),
            "{old} bytes before"
        );
    }
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn resume_skips_equal_files_where_appending_is_impossible() {
    let directory = temporary_directory("transfer", "resume-no-append");
    let source = directory.join("data.txt");
    std::fs::write(&source, b"0123456789").expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let existing = target.join("data.txt");
    let server = Arc::new(TestFileSystem {
        no_append: true,
        ..TestFileSystem::default()
    });
    let queue = TransferQueue::default();
    let mut events = start(&queue);
    queue.set_policy(ConflictPolicy::Resume);
    for (before, after, skipped) in [
        (&b"ABCDEFGHIJ"[..], &b"ABCDEFGHIJ"[..], 1),
        (b"0123", b"0123456789", 0),
    ] {
        std::fs::write(&existing, before).expect("writing failed");
        let id = queue.add(request(local(), &source, server.clone(), &target));
        let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        assert_eq!(done.status, JobStatus::Completed);
        assert_eq!(done.skipped, skipped);
        assert_eq!(std::fs::read(&existing).expect("reading failed"), after);
    }
    assert_eq!(*server.write_offsets.lock().expect("poisoned"), [0]);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn uploads_start_over_where_the_server_refuses_to_resume_them() {
    let directory = temporary_directory("transfer", "resume-refused");
    let source = directory.join("data.bin");
    std::fs::write(&source, content(1000)).expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let existing = target.join("data.bin");
    std::fs::write(&existing, &content(1000)[..400]).expect("writing failed");
    let server = Arc::new(TestFileSystem {
        refuses_resume: true,
        ..TestFileSystem::default()
    });
    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let id = queue.add_with_policy(
        request(local(), &source, server.clone(), &target),
        ConflictPolicy::Resume,
    );
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(done.existing_bytes, 0);
    assert_eq!(
        std::fs::read(&existing).expect("reading failed"),
        content(1000)
    );
    assert_eq!(*server.write_offsets.lock().expect("poisoned"), [400, 0]);
    assert!(!server.can_append());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn retries_start_over_once_the_server_no_longer_resumes_uploads() {
    let directory = temporary_directory("transfer", "resume-lost");
    let source = directory.join("data.bin");
    std::fs::write(&source, content(100 * 1024)).expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let flaky: Arc<dyn FileSystem> = Arc::new(TestFileSystem {
        failures: AtomicU32::new(1),
        fail_after: 30 * 1024,
        ..TestFileSystem::default()
    });
    let server = Arc::new(TestFileSystem {
        refuses_resume: true,
        ..TestFileSystem::default()
    });
    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let id = queue.add(request(flaky, &source, server.clone(), &target));
    wait_for_status(&mut events, id, |status| *status == JobStatus::Retrying(1)).await;
    // Another upload found meanwhile that the server refuses `REST`.
    server.resume_refused.store(true, Ordering::SeqCst);
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(
        std::fs::read(target.join("data.bin")).expect("reading failed"),
        content(100 * 1024)
    );
    assert_eq!(*server.write_offsets.lock().expect("poisoned"), [0, 0]);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn writers_learn_the_size_and_the_kept_modification_time() {
    let directory = temporary_directory("transfer", "announced");
    let source = directory.join("data.txt");
    std::fs::write(&source, b"0123456789").expect("writing failed");
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_773_579_600);
    std::fs::File::options()
        .write(true)
        .open(&source)
        .and_then(|file| file.set_modified(time))
        .expect("touching failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let server = Arc::new(TestFileSystem::default());
    let queue = TransferQueue::default();
    queue.set_policy(ConflictPolicy::Overwrite);
    let mut events = start(&queue);
    for keep_modified in [true, false] {
        let id = queue.add_with(
            request(local(), &source, server.clone(), &target),
            JobOptions {
                keep_modified,
                ..JobOptions::default()
            },
        );
        let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        assert_eq!(done.status, JobStatus::Completed);
    }
    assert_eq!(
        *server.announced.lock().expect("poisoned"),
        [(10, Some(time)), (10, None)]
    );
    let downloads = directory.join("downloads");
    std::fs::create_dir_all(&downloads).expect("creating failed");
    let id = queue.add_with(
        request(server.clone(), &source, local(), &downloads),
        JobOptions {
            keep_modified: true,
            ..JobOptions::default()
        },
    );
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    let copied = std::fs::metadata(downloads.join("data.txt"))
        .and_then(|metadata| metadata.modified())
        .expect("no time");
    assert_eq!(copied, time);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn refused_files_are_not_retried() {
    assert!(!is_retryable(&Error::new(
        ErrorKind::InsufficientStorage,
        "/big.bin"
    )));
    assert!(is_retryable(&Error::new(
        ErrorKind::ConnectionFailed,
        "/big.bin"
    )));
}

#[tokio::test(flavor = "multi_thread")]
async fn job_policies_override_the_queue_policy() {
    let directory = temporary_directory("transfer", "job-policy");
    let source = directory.join("data.txt");
    std::fs::write(&source, b"new").expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    std::fs::write(target.join("data.txt"), b"old").expect("writing failed");

    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let id = queue.add_with_policy(
        request(local(), &source, local(), &target),
        ConflictPolicy::Overwrite,
    );
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(
        std::fs::read(target.join("data.txt")).expect("reading failed"),
        b"new"
    );
    assert_eq!(queue.policy(), ConflictPolicy::Ask);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn conflicts_wait_for_a_decision() {
    let directory = temporary_directory("transfer", "ask");
    let source = directory.join("source");
    std::fs::create_dir_all(&source).expect("creating failed");
    std::fs::write(source.join("one.txt"), b"new one").expect("writing failed");
    std::fs::write(source.join("two.txt"), b"new two").expect("writing failed");
    let target = directory.join("target/source");
    std::fs::create_dir_all(&target).expect("creating failed");
    std::fs::write(target.join("one.txt"), b"old").expect("writing failed");
    std::fs::write(target.join("two.txt"), b"old").expect("writing failed");

    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let id = queue.add(request(
        local(),
        &source,
        local(),
        &directory.join("target"),
    ));
    let conflict = match wait_until(&mut events, |event| {
        matches!(event, TransferEvent::Conflict(_))
    })
    .await
    {
        TransferEvent::Conflict(conflict) => conflict,
        _ => unreachable!(),
    };
    assert_eq!(conflict.job, id);
    assert_eq!(conflict.source_size, 7);
    assert_eq!(conflict.target_size, 3);
    assert!(conflict.target_path.ends_with("one.txt"));
    assert_eq!(queue.snapshots()[0].status, JobStatus::WaitingForDecision);

    queue.decide(id, ConflictDecision::Overwrite, true);
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(queue.policy(), ConflictPolicy::Overwrite);
    for name in ["one.txt", "two.txt"] {
        assert!(
            std::fs::read(target.join(name))
                .expect("reading failed")
                .starts_with(b"new")
        );
    }
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

// Control

#[tokio::test(flavor = "multi_thread")]
async fn jobs_pause_resume_and_cancel() {
    let directory = temporary_directory("transfer", "pause");
    let source = directory.join("slow.bin");
    std::fs::write(&source, content(200 * 1024)).expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let slow: Arc<dyn FileSystem> = Arc::new(TestFileSystem {
        delay: Some(Duration::from_millis(2)),
        ..TestFileSystem::default()
    });

    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let id = queue.add(request(Arc::clone(&slow), &source, local(), &target));
    wait_until(&mut events, |event| {
            matches!(event, TransferEvent::Updated(snapshot) if snapshot.transferred > 10 * 1024)
        })
        .await;
    queue.pause(id);
    let paused = wait_for_status(&mut events, id, |status| *status == JobStatus::Paused).await;
    assert!(paused.transferred < 200 * 1024);
    let partial = std::fs::metadata(target.join("slow.bin"))
        .expect("partial file missing")
        .len();
    assert!(partial > 0 && partial < 200 * 1024);

    queue.resume(id);
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(
        std::fs::read(target.join("slow.bin")).expect("reading failed"),
        content(200 * 1024)
    );

    let other_target = directory.join("other");
    std::fs::create_dir_all(&other_target).expect("creating failed");
    let other = queue.add(request(slow, &source, local(), &other_target));
    wait_for_status(&mut events, other, |status| *status == JobStatus::Running).await;
    queue.cancel(other);
    let cancelled = wait_for_status(&mut events, other, JobStatus::is_finished).await;
    assert_eq!(cancelled.status, JobStatus::Cancelled);

    queue.clear_finished();
    assert!(queue.snapshots().is_empty());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn connection_errors_are_retried_with_resume() {
    let directory = temporary_directory("transfer", "retry");
    let source = directory.join("flaky.bin");
    std::fs::write(&source, content(100 * 1024)).expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");

    let queue = TransferQueue::default();
    queue.set_retry_policy(RetryPolicy {
        delay: Duration::from_millis(10),
        ..RetryPolicy::default()
    });
    let mut events = start(&queue);
    let flaky: Arc<dyn FileSystem> = Arc::new(TestFileSystem {
        failures: AtomicU32::new(2),
        fail_after: 30 * 1024,
        ..TestFileSystem::default()
    });
    let id = queue.add(request(flaky, &source, local(), &target));
    wait_for_status(&mut events, id, |status| *status == JobStatus::Retrying(1)).await;
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(
        std::fs::read(target.join("flaky.bin")).expect("reading failed"),
        content(100 * 1024)
    );

    let broken: Arc<dyn FileSystem> = Arc::new(TestFileSystem {
        failures: AtomicU32::new(DEFAULT_RETRIES + 1),
        fail_after: 10 * 1024,
        ..TestFileSystem::default()
    });
    std::fs::remove_file(target.join("flaky.bin")).expect("removing failed");
    let id = queue.add(request(broken, &source, local(), &target));
    let failed = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert!(matches!(failed.status, JobStatus::Failed(_)));
    queue.retry(id);
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(
        std::fs::read(target.join("flaky.bin")).expect("reading failed"),
        content(100 * 1024)
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn parallelism_limits_running_jobs() {
    let directory = temporary_directory("transfer", "parallel");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let slow: Arc<dyn FileSystem> = Arc::new(TestFileSystem {
        delay: Some(Duration::from_millis(1)),
        ..TestFileSystem::default()
    });
    let queue = TransferQueue::new(2);
    let mut events = start(&queue);
    let mut ids = Vec::new();
    for index in 0..4 {
        let source = directory.join(format!("file{index}.bin"));
        std::fs::write(&source, content(40 * 1024)).expect("writing failed");
        ids.push(queue.add(request(Arc::clone(&slow), &source, local(), &target)));
    }
    let mut statuses: HashMap<JobId, JobStatus> = HashMap::new();
    let mut most = 0;
    while statuses.len() < 4 || statuses.values().any(|status| !status.is_finished()) {
        if let TransferEvent::Updated(snapshot) = wait_until(&mut events, |_| true).await {
            statuses.insert(snapshot.id, snapshot.status);
            most = most.max(
                statuses
                    .values()
                    .filter(|status| status.is_active())
                    .count(),
            );
        }
    }
    assert_eq!(most, 2);
    assert!(
        statuses
            .values()
            .all(|status| *status == JobStatus::Completed)
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[derive(Default)]
struct Peaks {
    statuses: HashMap<JobId, JobStatus>,
    total: usize,
    downloads: usize,
    uploads: usize,
}

impl Peaks {
    fn record(&mut self, snapshot: JobSnapshot, directions: &HashMap<JobId, TransferDirection>) {
        self.statuses.insert(snapshot.id, snapshot.status);
        let active: Vec<TransferDirection> = self
            .statuses
            .iter()
            .filter(|(_, status)| status.is_active())
            .filter_map(|(id, _)| directions.get(id).copied())
            .collect();
        self.total = self.total.max(active.len());
        self.downloads = self
            .downloads
            .max(active.iter().filter(|d| d.downloads()).count());
        self.uploads = self
            .uploads
            .max(active.iter().filter(|d| d.uploads()).count());
    }

    fn all_finished(&self, count: usize) -> bool {
        self.statuses.len() == count && self.statuses.values().all(JobStatus::is_finished)
    }
}

fn slow(remote: bool, delay: u64) -> Arc<dyn FileSystem> {
    Arc::new(TestFileSystem {
        delay: Some(Duration::from_millis(delay)),
        remote,
        ..TestFileSystem::default()
    })
}

fn remote() -> Arc<dyn FileSystem> {
    Arc::new(TestFileSystem {
        remote: true,
        ..TestFileSystem::default()
    })
}

fn add_jobs(
    queue: &TransferQueue,
    directory: &Path,
    jobs: &[Pair],
    size: usize,
) -> HashMap<JobId, TransferDirection> {
    let mut directions = HashMap::new();
    for (index, (source, target)) in jobs.iter().enumerate() {
        let file = directory.join(format!("file{index}.bin"));
        std::fs::write(&file, content(size)).expect("writing failed");
        let folder = directory.join(format!("target{index}"));
        std::fs::create_dir_all(&folder).expect("creating failed");
        let id = queue.add(request(
            Arc::clone(source),
            &file,
            Arc::clone(target),
            &folder,
        ));
        directions.insert(id, TransferDirection::of(source.as_ref(), target.as_ref()));
    }
    directions
}

#[tokio::test(flavor = "multi_thread")]
async fn direction_limits_cap_running_jobs() {
    let directory = temporary_directory("transfer", "directions");
    let queue = TransferQueue::new(3);
    queue.set_direction_limits(Some(1), Some(2));
    assert_eq!(queue.parallelism().download_limit(), 1);
    assert_eq!(queue.parallelism().upload_limit(), 2);
    let mut events = start(&queue);
    let jobs: Vec<_> = (0..6)
        .map(|index| {
            if index % 2 == 0 {
                (slow(true, 1), local())
            } else {
                (slow(false, 1), remote())
            }
        })
        .collect();
    let directions = add_jobs(&queue, &directory, &jobs, 40 * 1024);
    let mut peaks = Peaks::default();
    while !peaks.all_finished(jobs.len()) {
        if let TransferEvent::Updated(snapshot) = wait_until(&mut events, |_| true).await {
            peaks.record(snapshot, &directions);
        }
    }
    assert_eq!((peaks.downloads, peaks.uploads, peaks.total), (1, 2, 3));
    assert!(
        peaks
            .statuses
            .values()
            .all(|status| *status == JobStatus::Completed)
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn site_limits_cap_running_jobs_per_site() {
    let directory = temporary_directory("transfer", "site-limits");
    let queue = TransferQueue::new(6);
    let mut events = start(&queue);
    let alpha = SiteLimit::new("alpha", 1);
    let beta = SiteLimit::new("beta", 2);
    let plans: Vec<(Pair, Vec<SiteLimit>)> = vec![
        ((slow(true, 1), local()), vec![alpha.clone()]),
        ((slow(true, 1), local()), vec![alpha.clone()]),
        ((slow(true, 1), local()), vec![beta.clone()]),
        ((slow(true, 1), local()), vec![beta.clone()]),
        ((slow(true, 1), local()), vec![beta.clone()]),
        ((slow(true, 1), remote()), vec![alpha.clone(), beta.clone()]),
        ((slow(true, 1), local()), Vec::new()),
    ];
    let mut sites: HashMap<JobId, Vec<String>> = HashMap::new();
    for (index, ((source, target), limits)) in plans.iter().enumerate() {
        let file = directory.join(format!("file{index}.bin"));
        std::fs::write(&file, content(40 * 1024)).expect("writing failed");
        let folder = directory.join(format!("target{index}"));
        std::fs::create_dir_all(&folder).expect("creating failed");
        let id = queue.add_with(
            request(Arc::clone(source), &file, Arc::clone(target), &folder),
            JobOptions {
                site_limits: limits.clone(),
                ..JobOptions::default()
            },
        );
        sites.insert(id, limits.iter().map(|limit| limit.site.clone()).collect());
    }
    let mut statuses: HashMap<JobId, JobStatus> = HashMap::new();
    let mut peaks: HashMap<String, usize> = HashMap::new();
    let mut total = 0;
    while statuses.len() < plans.len() || !statuses.values().all(JobStatus::is_finished) {
        if let TransferEvent::Updated(snapshot) = wait_until(&mut events, |_| true).await {
            statuses.insert(snapshot.id, snapshot.status);
            let active: Vec<JobId> = statuses
                .iter()
                .filter(|(_, status)| status.is_active())
                .map(|(id, _)| *id)
                .collect();
            total = total.max(active.len());
            for site in ["alpha", "beta"] {
                let count = active
                    .iter()
                    .filter(|id| sites[*id].iter().any(|name| name == site))
                    .count();
                let peak = peaks.entry(site.to_string()).or_default();
                *peak = (*peak).max(count);
            }
        }
    }
    assert_eq!(peaks["alpha"], 1);
    assert_eq!(peaks["beta"], 2);
    assert!(total >= 3, "unlimited jobs should run next to limited ones");
    assert!(
        statuses
            .values()
            .all(|status| *status == JobStatus::Completed)
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn site_limits_are_at_least_one() {
    assert_eq!(SiteLimit::new("a", 0).max, 1);
    assert_eq!(SiteLimit::new("a", 3).max, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn server_to_server_copies_count_as_download_and_upload() {
    assert_eq!(
        TransferDirection::of(remote().as_ref(), remote().as_ref()),
        TransferDirection::ServerToServer
    );
    assert_eq!(
        TransferDirection::of(local().as_ref(), local().as_ref()),
        TransferDirection::Local
    );
    let directory = temporary_directory("transfer", "server-to-server");
    let queue = TransferQueue::new(4);
    queue.set_direction_limits(None, Some(1));
    let mut events = start(&queue);
    let jobs = [
        (slow(true, 1), remote()),
        (slow(false, 1), remote()),
        (slow(true, 1), local()),
    ];
    let directions = add_jobs(&queue, &directory, &jobs, 40 * 1024);
    let mut peaks = Peaks::default();
    while !peaks.all_finished(jobs.len()) {
        if let TransferEvent::Updated(snapshot) = wait_until(&mut events, |_| true).await {
            peaks.record(snapshot, &directions);
        }
    }
    assert_eq!(peaks.uploads, 1);
    assert_eq!(peaks.total, 2);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn parallelism_changes_apply_live() {
    let directory = temporary_directory("transfer", "live-parallel");
    let queue = TransferQueue::new(1);
    let mut events = start(&queue);
    let jobs: Vec<_> = (0..3).map(|_| (slow(true, 2), local())).collect();
    let directions = add_jobs(&queue, &directory, &jobs, 200 * 1024);
    let mut peaks = Peaks::default();
    let mut raised = false;
    while !peaks.all_finished(jobs.len()) {
        if let TransferEvent::Updated(snapshot) = wait_until(&mut events, |_| true).await {
            let running = snapshot.status == JobStatus::Running;
            peaks.record(snapshot, &directions);
            if running && !raised {
                assert_eq!(peaks.total, 1);
                queue.set_parallelism(3);
                raised = true;
            }
        }
    }
    assert_eq!(peaks.total, 3);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

// Retries

#[tokio::test(flavor = "multi_thread")]
async fn retries_follow_the_policy() {
    let directory = temporary_directory("transfer", "retry-policy");
    let source = directory.join("flaky.bin");
    std::fs::write(&source, content(20 * 1024)).expect("writing failed");
    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let flaky = |failures: u32| -> Arc<dyn FileSystem> {
        Arc::new(TestFileSystem {
            failures: AtomicU32::new(failures),
            fail_after: 4 * 1024,
            ..TestFileSystem::default()
        })
    };

    for (attempts, failures, completes) in [(0, 1, false), (1, 2, false), (2, 2, true)] {
        queue.set_retry_policy(RetryPolicy {
            attempts,
            delay: Duration::from_millis(100),
        });
        let target = directory.join(format!("target-{attempts}-{failures}"));
        std::fs::create_dir_all(&target).expect("creating failed");
        let started = Instant::now();
        let id = queue.add(request(flaky(failures), &source, local(), &target));
        let mut retries = Vec::new();
        let done = loop {
            let snapshot = wait_for_status(&mut events, id, |status| {
                status.is_finished() || matches!(status, JobStatus::Retrying(_))
            })
            .await;
            match snapshot.status {
                JobStatus::Retrying(attempt) => {
                    if retries.last() != Some(&attempt) {
                        retries.push(attempt);
                    }
                }
                _ => break snapshot,
            }
        };
        let expected: Vec<u32> = (1..=attempts.min(failures)).collect();
        assert_eq!(retries, expected, "{attempts} attempts");
        assert_eq!(
            done.status == JobStatus::Completed,
            completes,
            "{attempts} attempts"
        );
        let waited: u64 = (1..=attempts.min(failures))
            .map(|attempt| 100 * 2u64.pow(attempt - 1))
            .sum();
        assert!(
            started.elapsed() >= Duration::from_millis(waited),
            "{attempts} attempts took {:?}",
            started.elapsed()
        );
    }
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn retry_delays_double() {
    let policy = RetryPolicy {
        attempts: 10,
        delay: Duration::from_secs(3),
    };
    let delays: Vec<u64> = (1..=4)
        .map(|attempt| policy.delay_before(attempt).as_secs())
        .collect();
    assert_eq!(delays, [3, 6, 12, 24]);
    assert_eq!(RetryPolicy::default().attempts, 3);
    assert_eq!(RetryPolicy::default().delay, Duration::from_secs(1));
}

// Speed limits

async fn timed_copy(
    queue: &TransferQueue,
    events: &mut mpsc::UnboundedReceiver<TransferEvent>,
    directory: &Path,
    source: Arc<dyn FileSystem>,
    target: Arc<dyn FileSystem>,
    size: usize,
) -> Duration {
    let name = format!("limited-{}.bin", queue.snapshots().len());
    let file = directory.join(&name);
    std::fs::write(&file, content(size)).expect("writing failed");
    let folder = directory.join(format!("{name}-target"));
    std::fs::create_dir_all(&folder).expect("creating failed");
    let started = Instant::now();
    let id = queue.add(request(source, &file, target, &folder));
    let done = wait_for_status(events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(
        std::fs::read(folder.join(&name)).expect("reading failed"),
        content(size)
    );
    started.elapsed()
}

#[tokio::test(flavor = "multi_thread")]
async fn speed_limits_hold_the_rate_per_direction() {
    let directory = temporary_directory("transfer", "speed");
    let queue = TransferQueue::default();
    let mut events = start(&queue);
    queue.set_speed_limits(SpeedLimits {
        download: Some(256 * 1024),
        upload: Some(128 * 1024),
    });
    assert_eq!(queue.speed_limits().download, Some(256 * 1024));

    let size = 320 * 1024;
    let download = timed_copy(&queue, &mut events, &directory, remote(), local(), size).await;
    assert!(
        (Duration::from_millis(900)..Duration::from_secs(4)).contains(&download),
        "{download:?}"
    );
    let upload = timed_copy(&queue, &mut events, &directory, local(), remote(), size).await;
    assert!(
        (Duration::from_millis(2_000)..Duration::from_secs(6)).contains(&upload),
        "{upload:?}"
    );
    let copy = timed_copy(&queue, &mut events, &directory, remote(), remote(), size).await;
    assert!(copy >= Duration::from_millis(2_000), "{copy:?}");
    let local_copy = timed_copy(&queue, &mut events, &directory, local(), local(), size).await;
    assert!(local_copy < Duration::from_millis(900), "{local_copy:?}");

    queue.set_speed_limits(SpeedLimits::default());
    let unlimited = timed_copy(&queue, &mut events, &directory, remote(), local(), size).await;
    assert!(unlimited < Duration::from_millis(900), "{unlimited:?}");
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn speed_limits_are_shared_by_running_jobs() {
    let directory = temporary_directory("transfer", "shared-speed");
    let queue = TransferQueue::new(4);
    queue.set_speed_limits(SpeedLimits {
        download: Some(512 * 1024),
        upload: None,
    });
    let mut events = start(&queue);
    let jobs: Vec<_> = (0..4).map(|_| (remote(), local())).collect();
    let started = Instant::now();
    let directions = add_jobs(&queue, &directory, &jobs, 256 * 1024);
    let mut peaks = Peaks::default();
    while !peaks.all_finished(jobs.len()) {
        if let TransferEvent::Updated(snapshot) = wait_until(&mut events, |_| true).await {
            peaks.record(snapshot, &directions);
        }
    }
    let elapsed = started.elapsed();
    assert!(
        (Duration::from_millis(1_600)..Duration::from_secs(6)).contains(&elapsed),
        "{elapsed:?}"
    );
    assert_eq!(peaks.downloads, 4);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

// Unsafe names

#[derive(Debug, Default)]
struct ListedServer {
    label: String,
    folders: HashMap<String, Vec<Entry>>,
}

impl ListedServer {
    fn with(mut self, folder: &str, entries: Vec<Entry>) -> Self {
        self.folders.insert(folder.to_string(), entries);
        self
    }
}

fn listed(name: &str, kind: crate::EntryKind) -> Entry {
    Entry {
        name: name.to_string(),
        kind,
        size: (kind == crate::EntryKind::File).then_some(name.len() as u64),
        modified: None,
        is_link: false,
        permissions: None,
        owner: None,
    }
}

fn listed_file(name: &str) -> Entry {
    listed(name, crate::EntryKind::File)
}

fn listed_folder(name: &str) -> Entry {
    listed(name, crate::EntryKind::Directory)
}

impl FileSystem for ListedServer {
    fn label(&self) -> Option<String> {
        if self.label.is_empty() {
            Some("demo@files.example.test".to_string())
        } else {
            Some(self.label.clone())
        }
    }

    fn home(&self) -> BoxFuture<'_, Result<String>> {
        Box::pin(async { Ok("/".to_string()) })
    }

    fn list(&self, path: &str) -> BoxFuture<'_, Result<Vec<Entry>>> {
        let found = self
            .folders
            .get(path)
            .cloned()
            .ok_or_else(|| Error::new(ErrorKind::NotFound, path));
        Box::pin(async move { found })
    }

    fn metadata(&self, path: &str) -> BoxFuture<'_, Result<Entry>> {
        let name = self.file_name(path).to_string();
        let entry = if self.folders.contains_key(path) {
            listed_folder(&name)
        } else {
            listed_file(&name)
        };
        Box::pin(async move { Ok(entry) })
    }

    fn create_directory(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        let path = path.to_string();
        Box::pin(async move { Err(Error::new(ErrorKind::Unsupported, path)) })
    }

    fn remove_file(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        self.create_directory(path)
    }

    fn remove_directory(&self, path: &str) -> BoxFuture<'_, Result<()>> {
        self.create_directory(path)
    }

    fn rename(&self, from: &str, _to: &str) -> BoxFuture<'_, Result<()>> {
        self.create_directory(from)
    }

    fn open_read(&self, path: &str, _offset: u64) -> BoxFuture<'_, Result<Reader>> {
        let bytes = self.file_name(path).as_bytes().to_vec();
        Box::pin(async move { Ok(Box::new(std::io::Cursor::new(bytes)) as Reader) })
    }

    fn open_write(&self, path: &str, _offset: u64) -> BoxFuture<'_, Result<Writer>> {
        let path = path.to_string();
        Box::pin(async move { Err(Error::new(ErrorKind::Unsupported, path)) })
    }

    fn join(&self, base: &str, name: &str) -> String {
        crate::posix_path::join(base, name)
    }

    fn parent(&self, path: &str) -> Option<String> {
        crate::posix_path::parent(path)
    }
}

fn files_below(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for item in std::fs::read_dir(&folder)
            .expect("listing failed")
            .flatten()
        {
            let path = item.path();
            if path.is_dir() {
                pending.push(path.clone());
            }
            found.push(path);
        }
    }
    found.sort();
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn folder_downloads_skip_names_that_leave_the_target() {
    let directory = temporary_directory("transfer", "unsafe-names");
    let absolute = text(&directory.join("abs-escape.txt"));
    let target = directory.join("data").join("sub");
    std::fs::create_dir_all(&target).expect("creating failed");
    let server = ListedServer::default()
        .with(
            "/trav",
            vec![
                listed_file("good.txt"),
                listed_folder("inner"),
                listed_folder(".."),
                listed_folder("."),
                listed_folder(""),
                listed_file("../dotdot.txt"),
                listed_file("a/b.txt"),
                listed_file("..\\escape.txt"),
                listed_file(&absolute),
                listed_file("what?.txt"),
                listed_file("a:b"),
                listed_file("CON"),
                listed_file("trailing."),
            ],
        )
        .with("/trav/inner", vec![listed_file("deep.txt")])
        .with("/trav/..", vec![listed_file("dotdot.txt")])
        .with("/", vec![listed_file("dotdot.txt")]);
    let before = files_below(&directory);

    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let id = queue.add(TransferRequest {
        source: Arc::new(server),
        source_path: "/trav".to_string(),
        target: local(),
        target_directory: text(&target),
        target_name: None,
    });
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;

    let JobStatus::Failed(error) = &done.status else {
        panic!("the skipped names were not reported: {:?}", done.status);
    };
    assert_eq!(error.kind(), ErrorKind::InvalidName);
    let copied = target.join("trav");
    assert_eq!(
        std::fs::read(copied.join("good.txt")).expect("good.txt missing"),
        b"good.txt"
    );
    assert_eq!(
        std::fs::read(copied.join("inner").join("deep.txt")).expect("deep.txt missing"),
        b"deep.txt"
    );
    let mut rejected = vec![
        "/trav/..",
        "/trav/.",
        "/trav/",
        "/trav/../dotdot.txt",
        "/trav/a/b.txt",
    ];
    let absolute_shown = format!("/trav/{absolute}");
    rejected.push(&absolute_shown);
    if cfg!(windows) {
        rejected.extend([
            "/trav/..\\escape.txt",
            "/trav/what?.txt",
            "/trav/a:b",
            "/trav/CON",
            "/trav/trailing.",
        ]);
    }
    let mut reported = done.rejected.clone();
    reported.sort();
    rejected.sort_unstable();
    assert_eq!(reported, rejected);
    for path in &done.rejected {
        assert!(error.detail().contains(path.as_str()), "{path}");
    }

    let after = files_below(&directory);
    let outside: Vec<&PathBuf> = after
        .iter()
        .filter(|path| !before.contains(path) && !path.starts_with(&copied))
        .collect();
    assert!(
        outside.is_empty(),
        "written outside the target: {outside:?}"
    );
    assert!(!directory.join("data").join("dotdot.txt").exists());
    assert!(!directory.join("data").join("escape.txt").exists());
    assert!(!Path::new(&absolute).exists());
    let expected = if cfg!(windows) { 2 } else { 7 };
    assert_eq!(done.files_done, expected);

    queue.retry(id);
    let again = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert!(
        matches!(&again.status, JobStatus::Failed(error) if error.kind() == ErrorKind::InvalidName)
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn server_roots_are_downloaded_under_the_host_name() {
    let directory = temporary_directory("transfer", "server-root");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let server = ListedServer::default()
        .with("/", vec![listed_file("top.txt"), listed_folder("docs")])
        .with("/docs", vec![listed_file("a.txt")]);

    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let id = queue.add(TransferRequest {
        source: Arc::new(server),
        source_path: "/".to_string(),
        target: local(),
        target_directory: text(&target),
        target_name: None,
    });
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(done.name, "files.example.test");
    let copied = target.join("files.example.test");
    assert_eq!(done.target_path, text(&copied));
    assert_eq!(
        std::fs::read(copied.join("top.txt")).expect("top.txt missing"),
        b"top.txt"
    );
    assert!(copied.join("docs").join("a.txt").is_file());
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn root_names_come_from_the_label_and_are_made_safe() {
    let named = |label: &'static str, path: &str, target_name: Option<&str>| {
        job_name(&TransferRequest {
            source: Arc::new(ListedServer {
                label: label.to_string(),
                ..ListedServer::default()
            }),
            source_path: path.to_string(),
            target: local(),
            target_directory: String::new(),
            target_name: target_name.map(str::to_string),
        })
    };
    assert_eq!(
        named("demo@files.example.test", "/", None),
        "files.example.test"
    );
    assert_eq!(
        named("demo@files.example.test:2222", "/", None),
        "files.example.test_2222"
    );
    assert_eq!(named("demo@::1:2222", "/", None), "__1_2222");
    assert_eq!(named("demo@files.example.test", "/docs", None), "docs");
    assert_eq!(named("demo@files.example.test", "/docs/..", None), "..");
    assert_eq!(named("demo@files.example.test", "/", Some("copy")), "copy");
}

#[tokio::test(flavor = "multi_thread")]
async fn single_downloads_with_unsafe_names_fail_before_writing() {
    let directory = temporary_directory("transfer", "unsafe-single");
    let target = directory.join("data").join("sub");
    std::fs::create_dir_all(&target).expect("creating failed");
    let server: Arc<dyn FileSystem> =
        Arc::new(ListedServer::default().with("/trav", vec![listed_folder("..")]));
    let before = files_below(&directory);

    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let mut names = vec!["/trav/..", "/trav/."];
    if cfg!(windows) {
        names.extend(["/trav/what?.txt", "/trav/a:b", "/trav/CON"]);
    }
    for source_path in names {
        let id = queue.add(TransferRequest {
            source: Arc::clone(&server),
            source_path: source_path.to_string(),
            target: local(),
            target_directory: text(&target),
            target_name: None,
        });
        let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        assert!(
            matches!(&done.status, JobStatus::Failed(error) if error.kind() == ErrorKind::InvalidName),
            "{source_path}: {:?}",
            done.status
        );
    }
    assert_eq!(files_below(&directory), before);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

// Progress

#[test]
fn remaining_time_uses_the_speed() {
    let snapshot = JobSnapshot {
        id: 1,
        name: "a".to_string(),
        source_path: "a".to_string(),
        target_path: "b".to_string(),
        is_directory: false,
        status: JobStatus::Running,
        transferred: 1000,
        existing_bytes: 0,
        total: Some(5000),
        files_done: 0,
        files_total: Some(1),
        skipped: 0,
        rejected: Vec::new(),
        bytes_per_second: 400.0,
        current_file: None,
        checksum: None,
        elapsed: Duration::ZERO,
    };
    assert_eq!(snapshot.remaining_seconds(), Some(10));
    assert!((snapshot.fraction() - 0.2).abs() < 0.001);
    let stalled = JobSnapshot {
        bytes_per_second: 0.0,
        ..snapshot
    };
    assert_eq!(stalled.remaining_seconds(), None);
}

// Verification

#[tokio::test(flavor = "multi_thread")]
async fn verification_hashes_local_copies_and_checks_sizes_otherwise() {
    let directory = temporary_directory("transfer", "verify");
    let source = directory.join("data.bin");
    std::fs::write(&source, content(70_000)).expect("writing failed");
    let queue = TransferQueue::default();
    queue.set_checksum_mode(ChecksumMode::WhenSupported);
    let mut events = start(&queue);

    let target = directory.join("local");
    std::fs::create_dir_all(&target).expect("creating failed");
    let id = queue.add(request(local(), &source, local(), &target));
    let verified = wait_until(
        &mut events,
        |event| matches!(event, TransferEvent::Verified { job, .. } if *job == id),
    )
    .await;
    assert!(matches!(
        verified,
        TransferEvent::Verified {
            verification: Verification::Matched(crate::HashAlgorithm::Sha256),
            ..
        }
    ));
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(
        done.checksum,
        Some(Verification::Matched(crate::HashAlgorithm::Sha256))
    );

    let target = directory.join("remote");
    std::fs::create_dir_all(&target).expect("creating failed");
    let id = queue.add(request(local(), &source, remote(), &target));
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(done.checksum, Some(Verification::SizeChecked));

    queue.set_checksum_mode(ChecksumMode::Off);
    let target = directory.join("off");
    std::fs::create_dir_all(&target).expect("creating failed");
    let id = queue.add(request(local(), &source, local(), &target));
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.checksum, None);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_are_verified_by_what_was_copied_not_by_the_listed_size() {
    let directory = temporary_directory("transfer", "listed-size");
    let source = directory.join("source");
    std::fs::create_dir_all(&source).expect("creating failed");
    std::fs::write(source.join("data.bin"), content(3000)).expect("writing failed");
    std::fs::write(source.join("notes.txt"), b"hello").expect("writing failed");
    let queue = TransferQueue::default();
    queue.set_checksum_mode(ChecksumMode::WhenSupported);
    queue.set_retry_policy(RetryPolicy {
        delay: Duration::from_millis(10),
        ..RetryPolicy::default()
    });
    let mut events = start(&queue);

    // The listing knows no size, as for a link on an FTP server, or a smaller one, as for a
    // file that grew since; the last server cannot tell the size at all. A target with a fixed
    // length refuses a copy announced too short, and the retry announces the size the file has.
    let cases: [(ListedSize, bool, &[u64]); 3] = [
        (|_| None, false, &[3000, 5]),
        (|size| Some(size / 2), false, &[1500, 3000, 2, 5]),
        (|_| None, true, &[0, 0]),
    ];
    for (index, (listed_size, unknown_size, announced)) in cases.into_iter().enumerate() {
        let server: Arc<dyn FileSystem> = Arc::new(TestFileSystem {
            remote: true,
            hashes: true,
            listed_size: Some(listed_size),
            unknown_size,
            ..TestFileSystem::default()
        });
        let writer = Arc::new(TestFileSystem {
            hashes: true,
            no_append: true,
            strict_size: true,
            ..TestFileSystem::default()
        });
        let target = directory.join(format!("target-{index}"));
        std::fs::create_dir_all(&target).expect("creating failed");
        let id = queue.add(request(
            server,
            &source,
            Arc::clone(&writer) as Arc<dyn FileSystem>,
            &target,
        ));
        let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        assert_eq!(done.status, JobStatus::Completed, "case {index}");
        assert_eq!(
            done.checksum,
            Some(Verification::Matched(crate::HashAlgorithm::Sha256)),
            "case {index}"
        );
        assert_eq!(
            (done.transferred, done.total),
            (3005, Some(3005)),
            "case {index}"
        );
        assert_eq!(
            std::fs::read(target.join("source").join("data.bin")).expect("reading failed"),
            content(3000)
        );
        let sizes: Vec<u64> = writer
            .announced
            .lock()
            .expect("poisoned")
            .iter()
            .map(|(size, _)| *size)
            .collect();
        assert_eq!(sizes, announced, "case {index}");
    }
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn checksum_mismatches_fail_and_retry_from_scratch() {
    let directory = temporary_directory("transfer", "mismatch");
    let source = directory.join("data.bin");
    std::fs::write(&source, content(50_000)).expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let server = Arc::new(TestFileSystem {
        remote: true,
        hashes: true,
        wrong_hashes: Mutex::new(1),
        ..TestFileSystem::default()
    });
    let queue = TransferQueue::default();
    queue.set_checksum_mode(ChecksumMode::WhenSupported);
    let mut events = start(&queue);
    let server_file_system: Arc<dyn FileSystem> = Arc::clone(&server) as Arc<dyn FileSystem>;
    let id = queue.add(request(local(), &source, server_file_system, &target));
    let failed = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    let JobStatus::Failed(error) = &failed.status else {
        panic!("the mismatch was not reported: {:?}", failed.status);
    };
    assert_eq!(error.kind(), ErrorKind::ChecksumMismatch);
    assert_eq!(
        failed.checksum,
        Some(Verification::Mismatch(Some(crate::HashAlgorithm::Sha256)))
    );

    queue.retry(id);
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(
        *server.write_offsets.lock().expect("poisoned"),
        [0, 0],
        "the retry did not start from scratch"
    );
    assert_eq!(
        std::fs::read(target.join("data.bin")).expect("reading failed"),
        content(50_000)
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

// Failures

#[tokio::test(flavor = "multi_thread")]
async fn unreadable_entries_leave_the_others_and_are_tried_again_alone() {
    let directory = temporary_directory("transfer", "unreadable");
    let source = directory.join("source");
    std::fs::create_dir_all(source.join("locked")).expect("creating failed");
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(source.join(name), name).expect("writing failed");
    }
    std::fs::write(source.join("locked").join("d.txt"), b"d.txt").expect("writing failed");
    let server = Arc::new(TestFileSystem::default());
    let writer = Arc::new(TestFileSystem::default());
    let job = |target: &Path| {
        request(
            Arc::clone(&server) as Arc<dyn FileSystem>,
            &source,
            Arc::clone(&writer) as Arc<dyn FileSystem>,
            target,
        )
    };
    let queue = TransferQueue::default();
    let mut events = start(&queue);

    // Retried in the same session, and restored after a restart.
    for restart in [false, true] {
        *server.denied.lock().expect("poisoned") = vec!["b.txt", "locked"];
        writer.write_offsets.lock().expect("poisoned").clear();
        let target = directory.join(format!("target-{restart}"));
        std::fs::create_dir_all(&target).expect("creating failed");
        let copied = target.join("source");
        let id = queue.add_with_policy(job(&target), ConflictPolicy::Overwrite);
        let failed = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        let JobStatus::Failed(error) = &failed.status else {
            panic!("the job did not fail: {:?}", failed.status);
        };
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        assert_eq!(
            error.detail(),
            format!(
                "{}, {}",
                text(&source.join("locked")),
                text(&source.join("b.txt"))
            )
        );
        assert_eq!((failed.files_done, failed.files_total), (2, Some(3)));
        for name in ["a.txt", "c.txt"] {
            assert_eq!(
                std::fs::read(copied.join(name)).expect("reading failed"),
                name.as_bytes()
            );
        }
        assert!(!copied.join("b.txt").exists());
        assert!(copied.join("locked").is_dir());
        let states = queue.job_states();
        let state = states.iter().find(|state| state.id == id).expect("state");
        assert_eq!(state.resume.failed, [text(&copied.join("b.txt"))]);

        server.denied.lock().expect("poisoned").clear();
        let done = if restart {
            let restarted = TransferQueue::default();
            let mut restarted_events = start(&restarted);
            let restored = restarted.add_paused(
                job(&target),
                JobOptions {
                    policy: Some(ConflictPolicy::Overwrite),
                    ..JobOptions::default()
                },
                state.resume.clone(),
            );
            restarted.resume(restored);
            wait_for_status(&mut restarted_events, restored, JobStatus::is_finished).await
        } else {
            queue.retry(id);
            wait_for_status(&mut events, id, JobStatus::is_finished).await
        };
        assert_eq!(done.status, JobStatus::Completed, "restart {restart}");
        assert_eq!((done.files_done, done.files_total), (4, Some(4)));
        assert_eq!((done.transferred, done.total), (20, Some(20)));
        assert_eq!(
            std::fs::read(copied.join("b.txt")).expect("reading failed"),
            b"b.txt"
        );
        assert_eq!(
            std::fs::read(copied.join("locked").join("d.txt")).expect("reading failed"),
            b"d.txt"
        );
        // The first run wrote a.txt and c.txt, the second only b.txt and d.txt.
        assert_eq!(writer.write_offsets.lock().expect("poisoned").len(), 4);
    }
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn entries_of_a_folder_that_cannot_be_created_fail_with_it() {
    let directory = temporary_directory("transfer", "folder-blocked");
    let source = directory.join("source");
    std::fs::create_dir_all(source.join("sub").join("deeper")).expect("creating failed");
    std::fs::write(source.join("sub").join("x.txt"), b"x").expect("writing failed");
    std::fs::write(source.join("sub").join("deeper").join("y.txt"), b"y").expect("writing failed");
    std::fs::write(source.join("w.txt"), b"w").expect("writing failed");
    std::fs::write(source.join("z.txt"), b"z").expect("writing failed");
    let target = directory.join("target");
    let copied = target.join("source");
    std::fs::create_dir_all(&copied).expect("creating failed");
    std::fs::write(copied.join("sub"), b"a file in the way").expect("writing failed");
    let server = Arc::new(TestFileSystem {
        denied: Mutex::new(vec!["w.txt"]),
        ..TestFileSystem::default()
    });
    let writer = Arc::new(TestFileSystem::default());
    let queue = TransferQueue::default();
    let mut events = start(&queue);

    let id = queue.add_with_policy(
        request(
            Arc::clone(&server) as Arc<dyn FileSystem>,
            &source,
            Arc::clone(&writer) as Arc<dyn FileSystem>,
            &target,
        ),
        ConflictPolicy::Overwrite,
    );
    let failed = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    let JobStatus::Failed(error) = &failed.status else {
        panic!("the job did not fail: {:?}", failed.status);
    };
    // The folder is named once for all its entries; errors of different kinds name no kind.
    assert_eq!(error.kind(), ErrorKind::Other);
    assert_eq!(
        error.detail(),
        format!(
            "{}, {}",
            text(&copied.join("sub")),
            text(&source.join("w.txt"))
        )
    );
    assert_eq!(failed.files_done, 1);
    assert_eq!(
        std::fs::read(copied.join("z.txt")).expect("reading failed"),
        b"z"
    );
    assert_eq!(writer.write_offsets.lock().expect("poisoned").len(), 1);

    std::fs::remove_file(copied.join("sub")).expect("removing failed");
    server.denied.lock().expect("poisoned").clear();
    queue.retry(id);
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(done.files_done, 4);
    assert_eq!(
        std::fs::read(copied.join("sub").join("deeper").join("y.txt")).expect("reading failed"),
        b"y"
    );
    assert_eq!(writer.write_offsets.lock().expect("poisoned").len(), 4);
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

// Restoring

#[tokio::test(flavor = "multi_thread")]
async fn restored_jobs_stay_paused_and_resume_partial_files() {
    let directory = temporary_directory("transfer", "restore");
    let source = directory.join("big.bin");
    std::fs::write(&source, content(100_000)).expect("writing failed");
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    let partial = target.join("big.bin");
    std::fs::write(&partial, &content(100_000)[..30_000]).expect("writing failed");
    let writer = Arc::new(TestFileSystem::default());

    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let point = ResumePoint {
        partial: vec![(text(&partial), text(&partial))],
        ..ResumePoint::default()
    };
    let writer_file_system: Arc<dyn FileSystem> = Arc::clone(&writer) as Arc<dyn FileSystem>;
    let id = queue.add_paused(
        request(local(), &source, writer_file_system, &target),
        JobOptions::default(),
        point.clone(),
    );
    assert_eq!(queue.snapshots()[0].status, JobStatus::Paused);
    let saved = queue.job_states();
    assert_eq!(saved[0].resume, point);
    assert_eq!(saved[0].target_directory, text(&target));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(queue.snapshots()[0].status, JobStatus::Paused);

    assert!(queue.rebind(id, Some(local()), None));
    queue.resume(id);
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(*writer.write_offsets.lock().expect("poisoned"), [30_000]);
    assert_eq!(
        std::fs::read(&partial).expect("reading failed"),
        content(100_000)
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn restored_folders_continue_after_the_checkpoint() {
    let directory = temporary_directory("transfer", "restore-folder");
    let source = directory.join("src");
    std::fs::create_dir_all(&source).expect("creating failed");
    std::fs::write(source.join("a.txt"), b"new a").expect("writing failed");
    std::fs::write(source.join("b.txt"), b"new b").expect("writing failed");
    let queue = TransferQueue::default();
    let mut events = start(&queue);

    for (checkpoint, expected) in [("a.txt", &b"old a"[..]), ("gone.txt", b"new a")] {
        let target = directory.join(format!("target-{checkpoint}"));
        let copied = target.join("src");
        std::fs::create_dir_all(&copied).expect("creating failed");
        std::fs::write(copied.join("a.txt"), b"old a").expect("writing failed");
        let point = ResumePoint {
            next_item: 2,
            checkpoint: Some(text(&copied.join(checkpoint))),
            ..ResumePoint::default()
        };
        let id = queue.add_paused(
            request(local(), &source, local(), &target),
            JobOptions {
                policy: Some(ConflictPolicy::Overwrite),
                ..JobOptions::default()
            },
            point.clone(),
        );
        let states = queue.job_states();
        let state = states.iter().find(|state| state.id == id).expect("state");
        assert_eq!(state.resume, point);
        queue.resume(id);
        let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
        assert_eq!(done.status, JobStatus::Completed);
        assert_eq!(done.files_done, 2);
        assert_eq!(
            std::fs::read(copied.join("a.txt")).expect("reading failed"),
            expected,
            "{checkpoint}"
        );
        assert_eq!(
            std::fs::read(copied.join("b.txt")).expect("reading failed"),
            b"new b"
        );
    }
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn paused_folder_jobs_report_their_checkpoint() {
    let directory = temporary_directory("transfer", "checkpoint");
    let source = directory.join("src");
    std::fs::create_dir_all(&source).expect("creating failed");
    for index in 0..4 {
        std::fs::write(source.join(format!("{index}.bin")), content(1024)).expect("writing failed");
    }
    let target = directory.join("target");
    std::fs::create_dir_all(&target).expect("creating failed");
    // The third file never delivers data, so the job is certainly still running when it pauses.
    let reader = Arc::new(TestFileSystem {
        stall: Some("2.bin"),
        ..TestFileSystem::default()
    });
    let queue = TransferQueue::default();
    let mut events = start(&queue);
    let id = queue.add(request(
        Arc::clone(&reader) as Arc<dyn FileSystem>,
        &source,
        local(),
        &target,
    ));
    timeout(Duration::from_secs(20), reader.stalled.notified())
        .await
        .expect("the third file was never opened");
    queue.pause(id);
    wait_for_status(&mut events, id, |status| *status == JobStatus::Paused).await;
    let state = queue.job_states().remove(0);
    assert_eq!(state.resume.next_item, 3, "{:?}", state.resume);
    assert_eq!(
        state.resume.checkpoint,
        Some(text(&target.join("src").join("1.bin")))
    );
    std::fs::remove_dir_all(directory).expect("cleaning up failed");
}

#[test]
fn decisions_become_policies() {
    assert_eq!(
        ConflictPolicy::from(ConflictDecision::Rename),
        ConflictPolicy::Rename
    );
    assert_eq!(ConflictPolicy::default(), ConflictPolicy::Ask);
}

// Spelling

struct CaseRun {
    conflicts: Vec<Conflict>,
    target: Arc<CaseFileSystem>,
}

// Answers every question with the decision and returns what was asked.
async fn run_case_copy(
    source: &[(&str, &str)],
    source_path: &str,
    target: CaseFileSystem,
    policy: ConflictPolicy,
    decision: ConflictDecision,
) -> CaseRun {
    let target = Arc::new(target.with_folder("/t"));
    let queue = TransferQueue::new(1);
    queue.set_policy(policy);
    let mut events = start(&queue);
    let id = queue.add(TransferRequest {
        source: Arc::new(CaseFileSystem::new(false, source)),
        source_path: source_path.to_string(),
        target: Arc::clone(&target) as Arc<dyn FileSystem>,
        target_directory: "/t".to_string(),
        target_name: None,
    });
    let mut conflicts = Vec::new();
    timeout(Duration::from_secs(20), async {
        loop {
            match events.recv().await.expect("the queue stopped") {
                TransferEvent::Conflict(conflict) => {
                    queue.decide(conflict.job, decision, false);
                    conflicts.push(conflict);
                }
                TransferEvent::Updated(snapshot)
                    if snapshot.id == id && snapshot.status.is_finished() =>
                {
                    assert_eq!(snapshot.status, JobStatus::Completed, "{snapshot:?}");
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("timed out");
    CaseRun { conflicts, target }
}

fn spellings() -> [(&'static str, &'static str); 3] {
    [
        ("/s/photos/A.txt", "upper"),
        ("/s/photos/a.txt", "lower"),
        ("/s/photos/b.txt", "other"),
    ]
}

fn pairs(contents: &[(&str, &str)]) -> Vec<(String, String)> {
    contents
        .iter()
        .map(|(path, content)| ((*path).to_string(), (*content).to_string()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn folder_copies_ask_before_a_second_spelling_replaces_the_first() {
    for policy in [
        ConflictPolicy::Overwrite,
        ConflictPolicy::Resume,
        ConflictPolicy::Ask,
    ] {
        let run = run_case_copy(
            &spellings(),
            "/s/photos",
            CaseFileSystem::new(true, &[]),
            policy,
            ConflictDecision::Skip,
        )
        .await;
        assert_eq!(run.conflicts.len(), 1, "{policy:?}: {:?}", run.conflicts);
        let conflict = &run.conflicts[0];
        assert_eq!(conflict.target_path, "/t/photos/a.txt");
        assert_eq!(
            conflict.existing_name,
            Some(ExistingName::DiffersInCase("A.txt".to_string()))
        );
        assert_eq!(
            run.target.contents(),
            pairs(&[("/t/photos/A.txt", "upper"), ("/t/photos/b.txt", "other")]),
            "{policy:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn targets_that_tell_case_apart_get_every_spelling_without_listing() {
    let run = run_case_copy(
        &spellings(),
        "/s/photos",
        CaseFileSystem::new(false, &[("/t/photos/a.txt", "old")]),
        ConflictPolicy::Overwrite,
        ConflictDecision::Skip,
    )
    .await;
    assert!(run.conflicts.is_empty(), "{:?}", run.conflicts);
    assert_eq!(
        run.target.contents(),
        pairs(&[
            ("/t/photos/A.txt", "upper"),
            ("/t/photos/a.txt", "lower"),
            ("/t/photos/b.txt", "other"),
        ])
    );
    assert_eq!(run.target.listings.load(Ordering::Relaxed), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn existing_files_under_another_spelling_are_not_replaced_silently() {
    let existing = [("/t/photos/README.md", "kept"), ("/t/photos/b.txt", "old")];
    let source = [("/s/photos/readme.md", "new"), ("/s/photos/b.txt", "new")];
    let run = run_case_copy(
        &source,
        "/s/photos",
        CaseFileSystem::new(true, &existing),
        ConflictPolicy::Overwrite,
        ConflictDecision::Skip,
    )
    .await;
    assert_eq!(run.conflicts.len(), 1, "{:?}", run.conflicts);
    assert_eq!(
        run.conflicts[0].existing_name,
        Some(ExistingName::DiffersInCase("README.md".to_string()))
    );
    assert_eq!(
        run.target.contents(),
        pairs(&[("/t/photos/README.md", "kept"), ("/t/photos/b.txt", "new")])
    );

    let run = run_case_copy(
        &source,
        "/s/photos",
        CaseFileSystem::new(true, &existing),
        ConflictPolicy::Overwrite,
        ConflictDecision::Overwrite,
    )
    .await;
    assert_eq!(run.conflicts.len(), 1);
    assert_eq!(
        run.target.contents(),
        pairs(&[("/t/photos/README.md", "new"), ("/t/photos/b.txt", "new")])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_under_another_spelling_are_named_in_full() {
    let run = run_case_copy(
        &[("/s/photos/a.txt", "new")],
        "/s/photos",
        CaseFileSystem::new(true, &[("/t/Photos/a.txt", "old")]),
        ConflictPolicy::Overwrite,
        ConflictDecision::Skip,
    )
    .await;
    assert_eq!(run.conflicts.len(), 1, "{:?}", run.conflicts);
    assert_eq!(
        run.conflicts[0].existing_name,
        Some(ExistingName::DiffersInCase("/t/Photos/a.txt".to_string()))
    );
    assert_eq!(run.target.contents(), pairs(&[("/t/Photos/a.txt", "old")]));
}

#[tokio::test(flavor = "multi_thread")]
async fn exact_names_are_replaced_as_before_with_one_listing_per_folder() {
    let existing = [
        ("/t/photos/one.txt", "old"),
        ("/t/photos/two.txt", "old"),
        ("/t/photos/three.txt", "old"),
    ];
    let source = [
        ("/s/photos/one.txt", "new"),
        ("/s/photos/two.txt", "new"),
        ("/s/photos/three.txt", "new"),
    ];
    let run = run_case_copy(
        &source,
        "/s/photos",
        CaseFileSystem::new(true, &existing),
        ConflictPolicy::Overwrite,
        ConflictDecision::Skip,
    )
    .await;
    assert!(run.conflicts.is_empty(), "{:?}", run.conflicts);
    assert!(
        run.target
            .contents()
            .iter()
            .all(|(_, content)| content == "new")
    );
    // The target folder and the folder of the job.
    assert_eq!(run.target.listings.load(Ordering::Relaxed), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn targets_that_tell_case_apart_are_asked_once_per_folder() {
    let existing = [
        ("/t/photos/one.txt", "old"),
        ("/t/photos/two.txt", "old"),
        ("/t/photos/three.txt", "old"),
        ("/t/photos/sub/four.txt", "old"),
    ];
    let source = [
        ("/s/photos/one.txt", "new"),
        ("/s/photos/two.txt", "new"),
        ("/s/photos/three.txt", "new"),
        ("/s/photos/sub/four.txt", "new"),
    ];
    let run = run_case_copy(
        &source,
        "/s/photos",
        CaseFileSystem::new(false, &existing),
        ConflictPolicy::Overwrite,
        ConflictDecision::Skip,
    )
    .await;
    assert!(run.conflicts.is_empty(), "{:?}", run.conflicts);
    assert!(
        run.target
            .contents()
            .iter()
            .all(|(_, content)| content == "new")
    );
    let looked_up = run.target.looked_up.lock().expect("poisoned").clone();
    let probes: Vec<&String> = looked_up
        .iter()
        .filter(|path| path.contains("PHOTOS"))
        .collect();
    assert_eq!(probes, ["/t/PHOTOS/ONE.TXT", "/t/PHOTOS/SUB/FOUR.TXT"]);
}

#[test]
fn listings_find_the_exact_name_before_the_first_other_spelling() {
    let mut listing = Listing::default();
    for name in ["Notes.txt", "NOTES.txt", "notes.txt", "other"] {
        listing.add(name.to_string());
    }
    assert_eq!(listing.find("notes.txt"), Listed::Exact);
    assert_eq!(
        listing.find("NoTeS.txt"),
        Listed::Other("Notes.txt".to_string())
    );
    assert_eq!(listing.find("missing"), Listed::Missing);
}

#[tokio::test(flavor = "multi_thread")]
async fn skipping_and_keeping_both_need_no_question() {
    let source = [("/s/notes.txt", "new")];
    let existing = [("/t/Notes.txt", "old")];
    let run = run_case_copy(
        &source,
        "/s/notes.txt",
        CaseFileSystem::new(true, &existing),
        ConflictPolicy::Skip,
        ConflictDecision::Overwrite,
    )
    .await;
    assert!(run.conflicts.is_empty());
    assert_eq!(run.target.contents(), pairs(&[("/t/Notes.txt", "old")]));
    assert_eq!(run.target.listings.load(Ordering::Relaxed), 0);

    let run = run_case_copy(
        &source,
        "/s/notes.txt",
        CaseFileSystem::new(true, &existing),
        ConflictPolicy::Rename,
        ConflictDecision::Overwrite,
    )
    .await;
    assert!(run.conflicts.is_empty());
    assert_eq!(
        run.target.contents(),
        pairs(&[("/t/Notes.txt", "old"), ("/t/notes (1).txt", "new")])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn known_names_are_not_checked() {
    let target = Arc::new(CaseFileSystem::new(true, &[("/t/Notes.txt", "old")]));
    let queue = TransferQueue::new(1);
    let mut events = start(&queue);
    let id = queue.add_with(
        TransferRequest {
            source: Arc::new(CaseFileSystem::new(false, &[("/s/notes.txt", "new")])),
            source_path: "/s/notes.txt".to_string(),
            target: Arc::clone(&target) as Arc<dyn FileSystem>,
            target_directory: "/t".to_string(),
            target_name: None,
        },
        JobOptions {
            policy: Some(ConflictPolicy::Overwrite),
            case_check: CaseCheck::Known,
            ..JobOptions::default()
        },
    );
    let done = wait_for_status(&mut events, id, JobStatus::is_finished).await;
    assert_eq!(done.status, JobStatus::Completed);
    assert_eq!(target.contents(), pairs(&[("/t/Notes.txt", "new")]));
    assert_eq!(target.listings.load(Ordering::Relaxed), 0);
}

// Runs the jobs to the end and answers each question with what `answer` returns for it.
async fn answer_until_done(
    queue: &TransferQueue,
    events: &mut mpsc::UnboundedReceiver<TransferEvent>,
    jobs: &[JobId],
    mut answer: impl FnMut(&Conflict) -> (ConflictDecision, bool),
) -> Vec<Conflict> {
    let mut conflicts = Vec::new();
    let mut finished = Vec::new();
    timeout(Duration::from_secs(20), async {
        while finished.len() < jobs.len() {
            match events.recv().await.expect("the queue stopped") {
                TransferEvent::Conflict(conflict) => {
                    let (decision, apply_to_all) = answer(&conflict);
                    queue.decide(conflict.job, decision, apply_to_all);
                    conflicts.push(conflict);
                }
                TransferEvent::Updated(snapshot)
                    if jobs.contains(&snapshot.id)
                        && snapshot.status.is_finished()
                        && !finished.contains(&snapshot.id) =>
                {
                    assert_eq!(snapshot.status, JobStatus::Completed, "{snapshot:?}");
                    finished.push(snapshot.id);
                }
                _ => {}
            }
        }
    })
    .await
    .expect("timed out");
    conflicts
}

fn copy_into_t(
    queue: &TransferQueue,
    source: &[(&str, &str)],
    source_path: &str,
    target: &Arc<CaseFileSystem>,
) -> JobId {
    queue.add(TransferRequest {
        source: Arc::new(CaseFileSystem::new(false, source)),
        source_path: source_path.to_string(),
        target: Arc::clone(target) as Arc<dyn FileSystem>,
        target_directory: "/t".to_string(),
        target_name: None,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn one_answer_for_all_covers_a_folder_in_another_spelling() {
    let existing = [
        ("/t/photos/a.txt", "old"),
        ("/t/photos/b.txt", "old"),
        ("/t/photos/c.txt", "old"),
    ];
    let source = [
        ("/s/Photos/a.txt", "new"),
        ("/s/Photos/b.txt", "new"),
        ("/s/Photos/c.txt", "new"),
    ];
    for policy in [ConflictPolicy::Ask, ConflictPolicy::Overwrite] {
        let target = Arc::new(CaseFileSystem::new(true, &existing).with_folder("/t"));
        let queue = TransferQueue::new(1);
        queue.set_policy(policy);
        let mut events = start(&queue);
        let id = copy_into_t(&queue, &source, "/s/Photos", &target);
        let conflicts = answer_until_done(&queue, &mut events, &[id], |_| {
            (ConflictDecision::Overwrite, true)
        })
        .await;
        assert_eq!(conflicts.len(), 1, "{policy:?}: {conflicts:?}");
        assert!(matches!(
            conflicts[0].existing_name,
            Some(ExistingName::DiffersInCase(_))
        ));
        assert_eq!(conflicts[0].run, id);
        assert_eq!(
            target.contents(),
            pairs(&[
                ("/t/photos/a.txt", "new"),
                ("/t/photos/b.txt", "new"),
                ("/t/photos/c.txt", "new"),
            ])
        );
        // The answer never becomes the queue policy.
        assert_eq!(queue.policy(), policy);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn answers_for_all_keep_to_their_kind_and_run() {
    let target = Arc::new(
        CaseFileSystem::new(
            true,
            &[
                ("/t/photos/a.txt", "old"),
                ("/t/photos/b.txt", "old"),
                ("/t/n.txt", "old"),
            ],
        )
        .with_folder("/t"),
    );
    let photos = |content| [("/s/Photos/a.txt", content), ("/s/Photos/b.txt", content)];
    let queue = TransferQueue::new(1);
    let mut events = start(&queue);
    let ids = [
        copy_into_t(&queue, &photos("first"), "/s/Photos", &target),
        copy_into_t(&queue, &photos("second"), "/s/Photos", &target),
        copy_into_t(&queue, &[("/s/n.txt", "new")], "/s/n.txt", &target),
        copy_into_t(&queue, &photos("fourth"), "/s/Photos", &target),
    ];
    let conflicts = answer_until_done(&queue, &mut events, &ids, |conflict| {
        match ids.iter().position(|&id| id == conflict.job) {
            Some(0) => (ConflictDecision::Overwrite, true),
            Some(1) => (ConflictDecision::Skip, true),
            Some(2) => (ConflictDecision::Overwrite, true),
            _ => (ConflictDecision::Skip, false),
        }
    })
    .await;
    let asked: Vec<JobId> = conflicts.iter().map(|conflict| conflict.job).collect();
    // Each folder copy is a run of its own, and the answer for all to the plain conflict sets
    // the queue policy, which still leaves the last copy asking for every file.
    assert_eq!(asked, [ids[0], ids[1], ids[2], ids[3], ids[3]]);
    assert_eq!(conflicts[2].existing_name, None);
    assert_eq!(queue.policy(), ConflictPolicy::Overwrite);
    assert_eq!(
        target.contents(),
        pairs(&[
            ("/t/n.txt", "new"),
            ("/t/photos/a.txt", "first"),
            ("/t/photos/b.txt", "first"),
        ])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn resuming_never_appends_to_a_file_in_another_spelling() {
    let target = Arc::new(CaseFileSystem::new(true, &[("/t/README.md", "old")]).with_folder("/t"));
    let queue = TransferQueue::new(1);
    let mut events = start(&queue);
    let id = copy_into_t(
        &queue,
        &[("/s/readme.md", "brand new")],
        "/s/readme.md",
        &target,
    );
    let conflicts = answer_until_done(&queue, &mut events, &[id], |_| {
        (ConflictDecision::Resume, false)
    })
    .await;
    assert_eq!(conflicts.len(), 1);
    assert!(conflicts[0].can_resume);
    assert_eq!(target.contents(), pairs(&[("/t/README.md", "brand new")]));

    // A remembered answer to resume never replaces a further file under another spelling.
    let target = Arc::new(
        CaseFileSystem::new(true, &[("/t/docs/A.md", "old"), ("/t/docs/B.md", "old")])
            .with_folder("/t"),
    );
    let queue = TransferQueue::new(1);
    let mut events = start(&queue);
    let source = [("/s/docs/a.md", "brand new"), ("/s/docs/b.md", "brand new")];
    let id = copy_into_t(&queue, &source, "/s/docs", &target);
    let conflicts = answer_until_done(&queue, &mut events, &[id], |conflict| {
        match conflict.target_path.as_str() {
            "/t/docs/a.md" => (ConflictDecision::Resume, true),
            _ => (ConflictDecision::Skip, false),
        }
    })
    .await;
    assert_eq!(conflicts.len(), 2, "{conflicts:?}");
    assert_eq!(
        target.contents(),
        pairs(&[("/t/docs/A.md", "brand new"), ("/t/docs/B.md", "old")])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn resuming_for_all_a_file_of_the_same_name_asks_for_another_spelling() {
    let target = Arc::new(
        CaseFileSystem::new(true, &[("/t/n.txt", "old"), ("/t/README.md", "kept")])
            .with_folder("/t"),
    );
    let queue = TransferQueue::new(1);
    let run = queue.new_run();
    let mut events = start(&queue);
    let add = |source_path: &str, content: &'static str, case_check| {
        let source: [(&str, &str); 1] = [(source_path, content)];
        queue.add_with(
            TransferRequest {
                source: Arc::new(CaseFileSystem::new(false, &source)),
                source_path: source_path.to_string(),
                target: Arc::clone(&target) as Arc<dyn FileSystem>,
                target_directory: "/t".to_string(),
                target_name: None,
            },
            JobOptions {
                policy: Some(ConflictPolicy::Ask),
                case_check,
                run: Some(run),
                ..JobOptions::default()
            },
        )
    };
    let ids = [
        add("/s/n.txt", "new", CaseCheck::Clash),
        add("/s/readme.md", "brand new", CaseCheck::Probe),
    ];
    let conflicts = answer_until_done(&queue, &mut events, &ids, |conflict| {
        match conflict.existing_name {
            Some(ExistingName::Same) => (ConflictDecision::Resume, true),
            _ => (ConflictDecision::Skip, false),
        }
    })
    .await;
    let names: Vec<_> = conflicts
        .iter()
        .map(|conflict| conflict.existing_name.clone())
        .collect();
    assert_eq!(
        names,
        [
            Some(ExistingName::Same),
            Some(ExistingName::DiffersInCase("README.md".to_string())),
        ]
    );
    assert_eq!(
        target.contents(),
        pairs(&[("/t/README.md", "kept"), ("/t/n.txt", "old")])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn targets_that_fold_ascii_only_still_check_the_other_files_of_a_folder() {
    let existing = [("/t/d/café.txt", "old"), ("/t/d/Photo.jpg", "kept")];
    let source = [("/s/d/café.txt", "new"), ("/s/d/photo.jpg", "new")];
    let run = run_case_copy(
        &source,
        "/s/d",
        CaseFileSystem::new(true, &existing),
        ConflictPolicy::Overwrite,
        ConflictDecision::Skip,
    )
    .await;
    assert_eq!(run.conflicts.len(), 1, "{:?}", run.conflicts);
    assert_eq!(
        run.conflicts[0].existing_name,
        Some(ExistingName::DiffersInCase("Photo.jpg".to_string()))
    );
    assert_eq!(
        run.target.contents(),
        pairs(&[("/t/d/Photo.jpg", "kept"), ("/t/d/café.txt", "new")])
    );
}

#[test]
fn spellings_swap_one_character_for_one() {
    assert_eq!(swap_case("Straße 1.TXT"), "sTRAßE 1.txt");
    assert_eq!(swap_case("123"), "123");
}
