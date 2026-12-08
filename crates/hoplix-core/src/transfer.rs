use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Notify, mpsc, oneshot, watch};

use crate::rate::RateLimiter;
use crate::{
    ChecksumMode, Error, ErrorKind, FileSystem, Result, Verification, Writer, can_resume,
    fallback_name, is_safe_name, is_same_file, shown_child, verify_copy,
};

// Constants

pub const DEFAULT_PARALLELISM: usize = 2;
pub const DEFAULT_RETRIES: u32 = 3;
pub const DEFAULT_RETRY_DELAY: Duration = Duration::from_secs(1);
const BUFFER_SIZE: usize = 128 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);
const SPEED_WINDOW: Duration = Duration::from_secs(3);
const MAX_DEPTH: usize = 64;

// Types

pub type JobId = u64;

#[derive(Debug, Clone)]
pub struct TransferRequest {
    pub source: Arc<dyn FileSystem>,
    pub source_path: String,
    pub target: Arc<dyn FileSystem>,
    pub target_directory: String,
    pub target_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferDirection {
    Local,
    Download,
    Upload,
    ServerToServer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parallelism {
    pub total: usize,
    pub downloads: Option<usize>,
    pub uploads: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub attempts: u32,
    pub delay: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpeedLimits {
    pub download: Option<u64>,
    pub upload: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    #[default]
    Ask,
    Overwrite,
    Skip,
    Resume,
    Rename,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JobOptions {
    pub policy: Option<ConflictPolicy>,
    pub keep_modified: bool,
    pub modified: Option<SystemTime>,
    pub site_limits: Vec<SiteLimit>,
    pub exclusive: Option<String>,
    pub case_check: CaseCheck,
    pub case_folders: usize,
    pub run: Option<JobId>,
}

// A target that ignores case finds an existing file under any spelling, so before a copy
// replaces it, the job checks that it really has the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaseCheck {
    #[default]
    Probe,
    Known,
    Clash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteLimit {
    pub site: String,
    pub max: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictDecision {
    Overwrite,
    Skip,
    Resume,
    Rename,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExistingName {
    Same,
    DiffersInCase(String),
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub job: JobId,
    pub target_path: String,
    pub source_size: u64,
    pub target_size: u64,
    pub can_resume: bool,
    pub existing_name: Option<ExistingName>,
    pub run: JobId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobStatus {
    Queued,
    Scanning,
    Running,
    Retrying(u32),
    WaitingForDecision,
    Verifying,
    Paused,
    Completed,
    Failed(Error),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JobSnapshot {
    pub id: JobId,
    pub name: String,
    pub source_path: String,
    pub target_path: String,
    pub is_directory: bool,
    pub status: JobStatus,
    pub transferred: u64,
    pub existing_bytes: u64,
    pub total: Option<u64>,
    pub files_done: usize,
    pub files_total: Option<usize>,
    pub skipped: usize,
    pub rejected: Vec<String>,
    pub bytes_per_second: f64,
    pub current_file: Option<String>,
    pub checksum: Option<Verification>,
    pub elapsed: Duration,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum TransferEvent {
    Updated(JobSnapshot),
    Removed(JobId),
    Conflict(Conflict),
    Verified {
        job: JobId,
        path: String,
        verification: Verification,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResumePoint {
    pub next_item: usize,
    pub checkpoint: Option<String>,
    pub partial: Vec<(String, String)>,
    pub fresh: Vec<String>,
    pub failed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JobState {
    pub id: JobId,
    pub source_path: String,
    pub target_directory: String,
    pub target_name: Option<String>,
    pub policy: Option<ConflictPolicy>,
    pub keep_modified: bool,
    pub status: JobStatus,
    pub resume: ResumePoint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Run,
    Pause,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    Directory {
        target: String,
    },
    File {
        source: String,
        target: String,
        size: Option<u64>,
        modified: Option<SystemTime>,
        levels: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Completed,
    Interrupted(Control),
}

// What became of an entry: the bytes a file holds now, or the signal that stopped it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileOutcome {
    Done { bytes: u64, skipped: bool },
    Interrupted(Control),
}

// A source folder that is listed during the job, with its place in the target.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Folder {
    source: String,
    target: String,
    depth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Resolution {
    Skip,
    Created(String),
    Copy { path: String, offset: u64 },
    Interrupted(Control),
}

// The names of a listed folder, and for each name in lower case the first listed spelling.
#[derive(Debug, Default)]
struct Listing {
    names: HashSet<String>,
    folded: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Listed {
    Exact,
    Other(String),
    Missing,
}

struct Job {
    snapshot: JobSnapshot,
    request: TransferRequest,
    options: JobOptions,
    direction: TransferDirection,
    control: watch::Sender<Control>,
    plan: Option<Vec<Item>>,
    next_item: usize,
    completed_bytes: u64,
    partial: HashMap<String, String>,
    fresh: HashSet<String>,
    failed: BTreeMap<usize, Error>,
    unlisted: Vec<(Folder, Error)>,
    restore: Option<ResumePoint>,
    started: Option<Instant>,
    pending: Option<oneshot::Sender<ConflictDecision>>,
    pending_case: bool,
    active: bool,
    last_emit: Option<Instant>,
    listings: HashMap<String, Listing>,
    case_sensitive_folders: HashSet<String>,
    run: JobId,
    case_answer: Option<ConflictDecision>,
}

struct State {
    jobs: Vec<Job>,
    next_id: JobId,
    parallelism: Parallelism,
    policy: ConflictPolicy,
    retry: RetryPolicy,
    checksum: ChecksumMode,
    events: Option<mpsc::UnboundedSender<TransferEvent>>,
}

struct Inner {
    state: Mutex<State>,
    wake: Notify,
    download_limit: RateLimiter,
    upload_limit: RateLimiter,
}

#[derive(Clone)]
pub struct TransferQueue {
    inner: Arc<Inner>,
}

struct Stream<'a> {
    source: &'a str,
    target: &'a str,
    offset: u64,
    size: Option<u64>,
    modified: Option<SystemTime>,
    limiters: &'a [&'a RateLimiter],
}

#[derive(Clone, Copy)]
struct FileItem<'a> {
    source: &'a str,
    target: &'a str,
    size: Option<u64>,
    modified: Option<SystemTime>,
    levels: usize,
}

struct Progress {
    samples: VecDeque<(Instant, u64)>,
    last_emit: Option<Instant>,
}

// Directions and limits

impl TransferDirection {
    pub fn of(source: &dyn FileSystem, target: &dyn FileSystem) -> Self {
        match (source.is_remote(), target.is_remote()) {
            (false, false) => Self::Local,
            (true, false) => Self::Download,
            (false, true) => Self::Upload,
            (true, true) => Self::ServerToServer,
        }
    }

    pub fn downloads(self) -> bool {
        matches!(self, Self::Download | Self::ServerToServer)
    }

    pub fn uploads(self) -> bool {
        matches!(self, Self::Upload | Self::ServerToServer)
    }
}

impl Parallelism {
    pub fn new(total: usize) -> Self {
        Self {
            total: total.max(1),
            downloads: None,
            uploads: None,
        }
    }

    pub fn download_limit(&self) -> usize {
        self.downloads
            .unwrap_or(self.total)
            .clamp(1, self.total.max(1))
    }

    pub fn upload_limit(&self) -> usize {
        self.uploads
            .unwrap_or(self.total)
            .clamp(1, self.total.max(1))
    }
}

impl SiteLimit {
    pub fn new(site: &str, max: usize) -> Self {
        Self {
            site: site.to_string(),
            max: max.max(1),
        }
    }
}

impl Default for Parallelism {
    fn default() -> Self {
        Self::new(DEFAULT_PARALLELISM)
    }
}

impl RetryPolicy {
    pub fn delay_before(&self, attempt: u32) -> Duration {
        let factor = 2u32.saturating_pow(attempt.saturating_sub(1));
        self.delay.saturating_mul(factor)
    }
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            attempts: DEFAULT_RETRIES,
            delay: DEFAULT_RETRY_DELAY,
        }
    }
}

// Jobs

impl Job {
    fn state(&self) -> JobState {
        let checkpoint = self
            .next_item
            .checked_sub(1)
            .and_then(|index| self.plan.as_ref()?.get(index))
            .map(|item| item.target().to_string());
        let resume = match (&self.restore, checkpoint) {
            (Some(point), _) if self.plan.is_none() => ResumePoint {
                partial: sorted_pairs(&self.partial),
                fresh: sorted(&self.fresh),
                ..point.clone()
            },
            (_, checkpoint) => ResumePoint {
                next_item: if checkpoint.is_some() {
                    self.next_item
                } else {
                    0
                },
                checkpoint,
                partial: sorted_pairs(&self.partial),
                fresh: sorted(&self.fresh),
                failed: self
                    .failed
                    .keys()
                    .filter_map(|index| self.plan.as_ref()?.get(*index))
                    .map(|item| item.target().to_string())
                    .collect(),
            },
        };
        JobState {
            id: self.snapshot.id,
            source_path: self.request.source_path.clone(),
            target_directory: self.request.target_directory.clone(),
            target_name: self.request.target_name.clone(),
            policy: self.options.policy,
            keep_modified: self.options.keep_modified,
            status: self.snapshot.status.clone(),
            resume,
        }
    }

    // What kept entries from being copied, as one error: entries that failed, folders that
    // could not be listed and names the target does not allow.
    fn problem(&self) -> Option<Error> {
        let mut seen = HashSet::new();
        // The entries of a folder that could not be created share its error.
        let mut errors: Vec<Error> = self
            .unlisted
            .iter()
            .map(|(_, error)| error)
            .chain(self.failed.values())
            .filter(|error| seen.insert(error.detail()))
            .cloned()
            .collect();
        if !self.snapshot.rejected.is_empty() {
            errors.push(Error::new(
                ErrorKind::InvalidName,
                self.snapshot.rejected.join(", "),
            ));
        }
        if errors.len() < 2 {
            return errors.pop();
        }
        let kind = errors[0].kind();
        let kind = if errors.iter().all(|error| error.kind() == kind) {
            kind
        } else {
            ErrorKind::Other
        };
        let details: Vec<&str> = errors.iter().map(Error::detail).collect();
        Some(Error::new(kind, details.join(", ")))
    }

    fn sites(&self) -> Vec<&str> {
        let mut sites: Vec<&str> = self
            .options
            .site_limits
            .iter()
            .map(|limit| limit.site.as_str())
            .collect();
        sites.sort_unstable();
        sites.dedup();
        sites
    }
}

// Statuses

impl JobStatus {
    pub fn is_finished(&self) -> bool {
        matches!(self, Self::Completed | Self::Failed(_) | Self::Cancelled)
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Scanning
                | Self::Running
                | Self::Retrying(_)
                | Self::WaitingForDecision
                | Self::Verifying
        )
    }
}

impl JobSnapshot {
    pub fn remaining_seconds(&self) -> Option<u64> {
        let total = self.total?;
        if self.bytes_per_second < 1.0 {
            return None;
        }
        let remaining = total.saturating_sub(self.transferred) as f64;
        Some((remaining / self.bytes_per_second).ceil() as u64)
    }

    pub fn fraction(&self) -> f32 {
        match self.total {
            Some(0) if self.status == JobStatus::Completed => 1.0,
            Some(0) | None => 0.0,
            Some(total) => (self.transferred as f64 / total as f64).min(1.0) as f32,
        }
    }
}

impl Listing {
    fn add(&mut self, name: String) {
        self.folded
            .entry(name.to_lowercase())
            .or_insert_with(|| name.clone());
        self.names.insert(name);
    }

    fn find(&self, name: &str) -> Listed {
        if self.names.contains(name) {
            return Listed::Exact;
        }
        match self.folded.get(&name.to_lowercase()) {
            Some(existing) => Listed::Other(existing.clone()),
            None => Listed::Missing,
        }
    }
}

impl From<ConflictDecision> for ConflictPolicy {
    fn from(decision: ConflictDecision) -> Self {
        match decision {
            ConflictDecision::Overwrite => Self::Overwrite,
            ConflictDecision::Skip => Self::Skip,
            ConflictDecision::Resume => Self::Resume,
            ConflictDecision::Rename => Self::Rename,
        }
    }
}

// Queue

impl Default for TransferQueue {
    fn default() -> Self {
        Self::new(DEFAULT_PARALLELISM)
    }
}

impl std::fmt::Debug for TransferQueue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TransferQueue")
            .finish_non_exhaustive()
    }
}

impl Hash for TransferQueue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.inner).hash(state);
    }
}

impl PartialEq for TransferQueue {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl TransferQueue {
    pub fn new(parallelism: usize) -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(State {
                    jobs: Vec::new(),
                    next_id: 1,
                    parallelism: Parallelism::new(parallelism),
                    policy: ConflictPolicy::default(),
                    retry: RetryPolicy::default(),
                    checksum: ChecksumMode::Off,
                    events: None,
                }),
                wake: Notify::new(),
                download_limit: RateLimiter::default(),
                upload_limit: RateLimiter::default(),
            }),
        }
    }

    pub fn subscribe(&self) -> mpsc::UnboundedReceiver<TransferEvent> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.state().events = Some(sender);
        receiver
    }

    pub async fn drive(self) {
        loop {
            self.start_ready();
            self.inner.wake.notified().await;
        }
    }

    // Jobs

    pub fn add(&self, request: TransferRequest) -> JobId {
        self.add_with(request, JobOptions::default())
    }

    pub fn add_with_policy(&self, request: TransferRequest, policy: ConflictPolicy) -> JobId {
        self.add_with(
            request,
            JobOptions {
                policy: Some(policy),
                ..JobOptions::default()
            },
        )
    }

    pub fn add_with(&self, request: TransferRequest, options: JobOptions) -> JobId {
        self.insert(request, options, None)
    }

    // Jobs added with the same run share the answers to conflicts about upper and lower case.
    // Run ids come from the job ids, so a job without a run forms one on its own.
    pub fn new_run(&self) -> JobId {
        let mut state = self.state();
        let run = state.next_id;
        state.next_id += 1;
        run
    }

    pub fn add_paused(
        &self,
        request: TransferRequest,
        options: JobOptions,
        resume: ResumePoint,
    ) -> JobId {
        self.insert(request, options, Some(resume))
    }

    fn insert(
        &self,
        request: TransferRequest,
        options: JobOptions,
        restore: Option<ResumePoint>,
    ) -> JobId {
        let name = job_name(&request);
        let target_path = request.target.join(&request.target_directory, &name);
        let direction = TransferDirection::of(request.source.as_ref(), request.target.as_ref());
        let mut state = self.state();
        let id = state.next_id;
        state.next_id += 1;
        let snapshot = JobSnapshot {
            id,
            name,
            source_path: request.source_path.clone(),
            target_path,
            is_directory: false,
            status: if restore.is_some() {
                JobStatus::Paused
            } else {
                JobStatus::Queued
            },
            transferred: 0,
            existing_bytes: 0,
            total: None,
            files_done: 0,
            files_total: None,
            skipped: 0,
            rejected: Vec::new(),
            bytes_per_second: 0.0,
            current_file: None,
            checksum: None,
            elapsed: Duration::ZERO,
        };
        emit(&state, TransferEvent::Updated(snapshot.clone()));
        let (partial, fresh) = restore
            .as_ref()
            .map(|point| {
                (
                    point.partial.iter().cloned().collect(),
                    point.fresh.iter().cloned().collect(),
                )
            })
            .unwrap_or_default();
        let run = options.run.unwrap_or(id);
        state.jobs.push(Job {
            snapshot,
            request,
            options,
            direction,
            control: watch::Sender::new(Control::Run),
            plan: None,
            next_item: 0,
            completed_bytes: 0,
            partial,
            fresh,
            failed: BTreeMap::new(),
            unlisted: Vec::new(),
            restore: restore.filter(|point| point.next_item > 0),
            started: None,
            pending: None,
            pending_case: false,
            active: false,
            last_emit: None,
            listings: HashMap::new(),
            case_sensitive_folders: HashSet::new(),
            run,
            case_answer: None,
        });
        drop(state);
        self.inner.wake.notify_one();
        id
    }

    pub fn snapshots(&self) -> Vec<JobSnapshot> {
        self.state()
            .jobs
            .iter()
            .map(|job| job.snapshot.clone())
            .collect()
    }

    pub fn job_states(&self) -> Vec<JobState> {
        self.state().jobs.iter().map(Job::state).collect()
    }

    pub fn request(&self, id: JobId) -> Option<TransferRequest> {
        self.with_job(id, |job| job.request.clone())
    }

    pub fn rebind(
        &self,
        id: JobId,
        source: Option<Arc<dyn FileSystem>>,
        target: Option<Arc<dyn FileSystem>>,
    ) -> bool {
        let mut rebound = false;
        self.change(id, |job| {
            if job.active {
                return;
            }
            if let Some(source) = source {
                job.request.source = source;
            }
            if let Some(target) = target {
                job.request.target = target;
            }
            job.direction =
                TransferDirection::of(job.request.source.as_ref(), job.request.target.as_ref());
            if job.plan.is_none() {
                let request = &job.request;
                job.snapshot.name = job_name(request);
                job.snapshot.target_path = request
                    .target
                    .join(&request.target_directory, &job.snapshot.name);
            }
            rebound = true;
        });
        rebound
    }

    pub fn pause(&self, id: JobId) {
        self.change(id, |job| {
            if job.active {
                job.control.send_replace(Control::Pause);
            } else if job.snapshot.status == JobStatus::Queued {
                job.snapshot.status = JobStatus::Paused;
            }
        });
    }

    pub fn resume(&self, id: JobId) {
        self.change(id, |job| {
            job.control.send_replace(Control::Run);
            if !job.active && job.snapshot.status == JobStatus::Paused {
                job.snapshot.status = JobStatus::Queued;
            }
        });
        self.inner.wake.notify_one();
    }

    pub fn cancel(&self, id: JobId) {
        self.change(id, |job| {
            job.pending = None;
            if job.active {
                job.control.send_replace(Control::Cancel);
            } else if !job.snapshot.status.is_finished() {
                job.snapshot.status = JobStatus::Cancelled;
            }
        });
    }

    pub fn retry(&self, id: JobId) {
        self.change(id, |job| {
            if !job.active
                && matches!(
                    job.snapshot.status,
                    JobStatus::Failed(_) | JobStatus::Cancelled
                )
            {
                job.control.send_replace(Control::Run);
                job.snapshot.status = JobStatus::Queued;
            }
        });
        self.inner.wake.notify_one();
    }

    pub fn remove(&self, id: JobId) {
        let mut state = self.state();
        if let Some(index) = state
            .jobs
            .iter()
            .position(|job| job.snapshot.id == id && !job.active)
        {
            state.jobs.remove(index);
            emit(&state, TransferEvent::Removed(id));
        }
    }

    pub fn clear_finished(&self) {
        let mut state = self.state();
        let mut finished = Vec::new();
        state.jobs.retain(|job| {
            let done = !job.active
                && matches!(
                    job.snapshot.status,
                    JobStatus::Completed | JobStatus::Cancelled
                );
            if done {
                finished.push(job.snapshot.id);
            }
            !done
        });
        for id in finished {
            emit(&state, TransferEvent::Removed(id));
        }
    }

    pub fn pause_all(&self) {
        for id in self.ids() {
            self.pause(id);
        }
    }

    pub fn resume_all(&self) {
        for id in self.ids() {
            self.resume(id);
        }
    }

    pub fn cancel_all(&self) {
        for id in self.ids() {
            self.cancel(id);
        }
    }

    // An answer for all to a conflict about upper and lower case holds for the further such
    // conflicts of the same run only. It never becomes the queue policy, which would replace
    // files under another name, and the queue policy never answers these conflicts.
    pub fn decide(&self, id: JobId, decision: ConflictDecision, apply_to_all: bool) {
        let mut state = self.state();
        let index = state.jobs.iter().position(|job| job.snapshot.id == id);
        if apply_to_all {
            match index.filter(|&index| state.jobs[index].pending_case) {
                Some(index) => {
                    let run = state.jobs[index].run;
                    for job in state.jobs.iter_mut().filter(|job| job.run == run) {
                        job.case_answer = Some(decision);
                    }
                }
                None => state.policy = decision.into(),
            }
        }
        if let Some(sender) = index.and_then(|index| state.jobs[index].pending.take()) {
            let _ = sender.send(decision);
        }
    }

    // Settings

    pub fn policy(&self) -> ConflictPolicy {
        self.state().policy
    }

    pub fn set_policy(&self, policy: ConflictPolicy) {
        self.state().policy = policy;
    }

    pub fn parallelism(&self) -> Parallelism {
        self.state().parallelism
    }

    pub fn set_parallelism(&self, total: usize) {
        self.state().parallelism.total = total.max(1);
        self.inner.wake.notify_one();
    }

    pub fn set_direction_limits(&self, downloads: Option<usize>, uploads: Option<usize>) {
        {
            let mut state = self.state();
            state.parallelism.downloads = downloads.map(|limit| limit.max(1));
            state.parallelism.uploads = uploads.map(|limit| limit.max(1));
        }
        self.inner.wake.notify_one();
    }

    pub fn retry_policy(&self) -> RetryPolicy {
        self.state().retry
    }

    pub fn set_retry_policy(&self, retry: RetryPolicy) {
        self.state().retry = retry;
    }

    pub fn checksum_mode(&self) -> ChecksumMode {
        self.state().checksum
    }

    pub fn set_checksum_mode(&self, mode: ChecksumMode) {
        self.state().checksum = mode;
    }

    pub fn speed_limits(&self) -> SpeedLimits {
        SpeedLimits {
            download: self.inner.download_limit.rate(),
            upload: self.inner.upload_limit.rate(),
        }
    }

    pub fn set_speed_limits(&self, limits: SpeedLimits) {
        self.inner.download_limit.set_rate(limits.download);
        self.inner.upload_limit.set_rate(limits.upload);
    }

    // Scheduling

    fn start_ready(&self) {
        let mut state = self.state();
        let parallelism = state.parallelism;
        let mut running = 0;
        let mut downloads = 0;
        let mut uploads = 0;
        for job in state.jobs.iter().filter(|job| job.active) {
            running += 1;
            downloads += usize::from(job.direction.downloads());
            uploads += usize::from(job.direction.uploads());
        }
        let mut per_site: HashMap<String, usize> = HashMap::new();
        let mut exclusive: HashSet<String> = HashSet::new();
        for job in state.jobs.iter().filter(|job| job.active) {
            for site in job.sites() {
                *per_site.entry(site.to_string()).or_default() += 1;
            }
            exclusive.extend(job.options.exclusive.clone());
        }
        let mut started = Vec::new();
        for job in &mut state.jobs {
            if running >= parallelism.total {
                break;
            }
            if job.active || job.snapshot.status != JobStatus::Queued {
                continue;
            }
            let direction = job.direction;
            if (direction.downloads() && downloads >= parallelism.download_limit())
                || (direction.uploads() && uploads >= parallelism.upload_limit())
            {
                continue;
            }
            if job.options.site_limits.iter().any(|limit| {
                per_site.get(&limit.site).copied().unwrap_or_default() >= limit.max.max(1)
            }) {
                continue;
            }
            if let Some(key) = &job.options.exclusive
                && !exclusive.insert(key.clone())
            {
                continue;
            }
            for site in job.sites() {
                *per_site.entry(site.to_string()).or_default() += 1;
            }
            downloads += usize::from(direction.downloads());
            uploads += usize::from(direction.uploads());
            job.active = true;
            job.started = Some(Instant::now());
            job.snapshot.status = if job.plan.is_some() {
                JobStatus::Running
            } else {
                JobStatus::Scanning
            };
            running += 1;
            started.push(job.snapshot.clone());
        }
        for snapshot in started {
            emit(&state, TransferEvent::Updated(snapshot.clone()));
            let queue = self.clone();
            tokio::spawn(async move {
                let result = queue.execute(snapshot.id).await;
                queue.finish(snapshot.id, result);
            });
        }
    }

    fn finish(&self, id: JobId, result: Result<Outcome>) {
        self.change(id, |job| {
            job.active = false;
            job.pending = None;
            if let Some(started) = job.started.take() {
                job.snapshot.elapsed += started.elapsed();
            }
            job.snapshot.bytes_per_second = 0.0;
            job.snapshot.current_file = None;
            let control = *job.control.borrow();
            job.snapshot.status = match result {
                Ok(Outcome::Completed) => JobStatus::Completed,
                Ok(Outcome::Interrupted(Control::Pause)) if control == Control::Run => {
                    JobStatus::Queued
                }
                Ok(Outcome::Interrupted(Control::Pause | Control::Run)) => JobStatus::Paused,
                Ok(Outcome::Interrupted(Control::Cancel)) => JobStatus::Cancelled,
                Err(error) => JobStatus::Failed(error),
            };
        });
        self.inner.wake.notify_one();
    }

    // Execution

    async fn execute(&self, id: JobId) -> Result<Outcome> {
        let Some((request, mut control, name, planned, direction)) = self.with_job(id, |job| {
            (
                job.request.clone(),
                job.control.subscribe(),
                job.snapshot.name.clone(),
                job.plan.is_some(),
                job.direction,
            )
        }) else {
            return Ok(Outcome::Interrupted(Control::Cancel));
        };
        // Others may change the target while the job waits, so listings are only kept per run.
        self.with_job(id, |job| {
            job.listings.clear();
            job.case_sensitive_folders.clear();
        });
        if !planned {
            let target_root = request
                .target
                .child(&request.target_directory, &name)
                .map_err(|_| {
                    let shown = match &request.target_name {
                        Some(_) => name.clone(),
                        None => request.source_path.clone(),
                    };
                    Error::new(ErrorKind::InvalidName, shown)
                })?;
            let Some(Scan {
                plan,
                is_directory,
                rejected,
                unlisted,
            }) = scan(&request, &target_root, &control).await?
            else {
                return Ok(Outcome::Interrupted(*control.borrow()));
            };
            let (files, total) = plan_size(&plan);
            self.change(id, |job| {
                if let Some(point) = job.restore.take() {
                    let reached = point.next_item.min(plan.len());
                    let matches = reached > 0
                        && point.checkpoint.as_deref() == plan.get(reached - 1).map(Item::target);
                    if matches {
                        let failed: HashSet<&str> =
                            point.failed.iter().map(String::as_str).collect();
                        let (failed, done): (Vec<_>, Vec<_>) = plan[..reached]
                            .iter()
                            .enumerate()
                            .partition(|(_, item)| failed.contains(item.target()));
                        // Each run tries failed entries first, which replaces this error.
                        job.failed = failed
                            .into_iter()
                            .map(|(index, item)| {
                                (index, Error::new(ErrorKind::Other, item.target()))
                            })
                            .collect();
                        let done = done.into_iter().filter_map(|(_, item)| match item {
                            Item::File { size, .. } => Some(size.unwrap_or(0)),
                            Item::Directory { .. } => None,
                        });
                        job.next_item = reached;
                        job.snapshot.files_done = done.clone().count();
                        job.completed_bytes = done.sum();
                        job.snapshot.transferred = job.completed_bytes;
                        job.snapshot.existing_bytes = job.completed_bytes;
                    }
                }
                job.plan = Some(plan);
                job.unlisted = unlisted;
                job.snapshot.is_directory = is_directory;
                job.snapshot.total = Some(total);
                job.snapshot.files_total = Some(files);
                job.snapshot.rejected = rejected;
                job.snapshot.status = JobStatus::Running;
            });
        } else if !self.relist(id, &request, &control).await? {
            return Ok(Outcome::Interrupted(*control.borrow()));
        }
        // Entries that failed before are tried again first, the job then goes on where it was.
        let mut retrying: VecDeque<usize> = self
            .with_job(id, |job| job.failed.keys().copied().collect())
            .unwrap_or_default();
        let mut failed_folders: HashMap<String, Error> = HashMap::new();
        loop {
            let current = *control.borrow();
            if current != Control::Run {
                return Ok(Outcome::Interrupted(current));
            }
            let again = retrying.pop_front();
            let Some((index, item)) = self
                .with_job(id, |job| {
                    let index = again.unwrap_or(job.next_item);
                    Some((index, job.plan.as_ref()?.get(index)?.clone()))
                })
                .flatten()
            else {
                return match self.with_job(id, |job| job.problem()).flatten() {
                    Some(error) => Err(error),
                    None => Ok(Outcome::Completed),
                };
            };
            // The entries of a folder that could not be created fail with it.
            let folder_failure = request
                .target
                .parent(item.target())
                .and_then(|parent| failed_folders.get(&parent).cloned());
            let result = match folder_failure {
                Some(error) => Err(error),
                None => {
                    self.run_item(id, &request, &item, direction, &mut control)
                        .await
                }
            };
            match result {
                Ok(FileOutcome::Interrupted(signal)) => return Ok(Outcome::Interrupted(signal)),
                Ok(FileOutcome::Done { bytes, skipped }) => self.progress(id, |job| {
                    if again.is_some() {
                        job.failed.remove(&index);
                    } else {
                        job.next_item += 1;
                    }
                    if let Item::File { target, size, .. } = &item {
                        job.partial.remove(target);
                        job.completed_bytes += bytes;
                        // The listing may have known no size or an older one.
                        if let Some(total) = job.snapshot.total.as_mut() {
                            *total = (*total + bytes).saturating_sub(size.unwrap_or(0));
                        }
                        job.snapshot.transferred = job.completed_bytes;
                        job.snapshot.files_done += 1;
                        if skipped {
                            job.snapshot.skipped += 1;
                            job.snapshot.existing_bytes += bytes;
                        }
                    }
                }),
                Err(error) if concerns_entry(&error) => {
                    if let Item::Directory { target } = &item {
                        failed_folders.insert(target.clone(), error.clone());
                    }
                    self.progress(id, |job| {
                        job.failed.insert(index, error);
                        if again.is_none() {
                            job.next_item += 1;
                        }
                    });
                }
                Err(error) => return Err(error),
            }
        }
    }

    // Lists the folders that could not be listed before and adds what they hold to the plan;
    // `false` when the job stopped meanwhile.
    async fn relist(
        &self,
        id: JobId,
        request: &TransferRequest,
        control: &watch::Receiver<Control>,
    ) -> Result<bool> {
        let folders: Vec<Folder> = self
            .with_job(id, |job| {
                job.unlisted
                    .iter()
                    .map(|(folder, _)| folder.clone())
                    .collect()
            })
            .unwrap_or_default();
        if folders.is_empty() {
            return Ok(true);
        }
        let Some(found) = walk(request, folders, control).await? else {
            return Ok(false);
        };
        let (files, bytes) = plan_size(&found.plan);
        self.change(id, |job| {
            job.unlisted = found.unlisted;
            job.snapshot.files_total = Some(job.snapshot.files_total.unwrap_or(0) + files);
            job.snapshot.total = Some(job.snapshot.total.unwrap_or(0) + bytes);
            job.snapshot.rejected.extend(found.rejected);
            if let Some(plan) = job.plan.as_mut() {
                plan.extend(found.plan);
            }
        });
        Ok(true)
    }

    async fn run_item(
        &self,
        id: JobId,
        request: &TransferRequest,
        item: &Item,
        direction: TransferDirection,
        control: &mut watch::Receiver<Control>,
    ) -> Result<FileOutcome> {
        match item {
            Item::Directory { target } => {
                if request.target.ensure_directory(target).await? {
                    self.remember_created(id, request.target.as_ref(), target);
                }
                Ok(FileOutcome::Done {
                    bytes: 0,
                    skipped: false,
                })
            }
            Item::File {
                source,
                target,
                size,
                modified,
                levels,
            } => {
                let file = request.source.file_name(source).to_string();
                self.progress(id, |job| job.snapshot.current_file = Some(file));
                let file = FileItem {
                    source,
                    target,
                    size: *size,
                    modified: *modified,
                    levels: *levels,
                };
                self.transfer_file(id, request, &file, direction, control)
                    .await
            }
        }
    }

    async fn transfer_file(
        &self,
        id: JobId,
        request: &TransferRequest,
        file: &FileItem<'_>,
        direction: TransferDirection,
        control: &mut watch::Receiver<Control>,
    ) -> Result<FileOutcome> {
        let FileItem {
            source,
            size: listed,
            modified,
            ..
        } = *file;
        // A file copied before may have changed since the listing.
        let again = self
            .with_job(id, |job| job.partial.contains_key(file.target))
            .unwrap_or(false);
        let mut size = if listed.is_none() || again {
            current_size(request, source, listed).await
        } else {
            listed
        };
        let file = &FileItem { size, ..*file };
        let resumable = can_resume(request.source.as_ref(), request.target.as_ref());
        let (path, mut offset) = match self.resolve(id, request, file, resumable, control).await? {
            Resolution::Skip => {
                return Ok(FileOutcome::Done {
                    bytes: size.unwrap_or(0),
                    skipped: true,
                });
            }
            Resolution::Interrupted(signal) => return Ok(FileOutcome::Interrupted(signal)),
            Resolution::Created(path) => {
                self.remember_created(id, request.target.as_ref(), &path);
                (path, 0)
            }
            Resolution::Copy { path, offset } => (path, if resumable { offset } else { 0 }),
        };
        let target = file.target;
        // Until the target is opened for writing it still holds what it held before, so neither
        // a retry nor a later run may take its size for a part of the copy.
        let mut opened = false;
        let base = self.with_job(id, |job| job.completed_bytes).unwrap_or(0);
        let options = self
            .with_job(id, |job| job.options.clone())
            .unwrap_or_default();
        let stamp = modified
            .or(options.modified)
            .filter(|_| options.keep_modified);
        let limiters = self.limiters(direction);
        let mut progress = Progress::new();
        let mut attempt = 0;
        let mut copied = 0;
        loop {
            let result = {
                let mut report = |position: u64| {
                    copied = position;
                    let now = Instant::now();
                    let speed = progress.record(now, position);
                    if progress.should_emit(now) {
                        self.progress(id, |job| {
                            job.snapshot.transferred = base + position;
                            job.snapshot.bytes_per_second = speed;
                            job.snapshot.status = JobStatus::Running;
                        });
                    }
                };
                let mut open = || {
                    if opened {
                        return;
                    }
                    opened = true;
                    self.progress(id, |job| {
                        if !job.partial.contains_key(target) {
                            job.snapshot.existing_bytes += offset;
                        }
                        job.partial.insert(target.to_string(), path.clone());
                        if !job.snapshot.is_directory {
                            job.snapshot.target_path.clone_from(&path);
                        }
                    });
                };
                let stream = Stream {
                    source,
                    target: &path,
                    offset,
                    size,
                    modified: stamp,
                    limiters: &limiters,
                };
                copy_stream(request, &stream, control, &mut open, &mut report).await
            };
            match result {
                Ok(Outcome::Completed) => {
                    if let Some(time) = stamp {
                        let _ = request.target.set_modified(&path, time).await;
                    }
                    if self.state().checksum != ChecksumMode::Off {
                        self.verify(id, request, file, &path, copied).await?;
                    }
                    return Ok(FileOutcome::Done {
                        bytes: copied,
                        skipped: false,
                    });
                }
                Ok(Outcome::Interrupted(signal)) => return Ok(FileOutcome::Interrupted(signal)),
                // A side that cannot continue the file after all, such as an FTP server that
                // refuses `REST` for uploads, gets the whole file.
                Err(error) if error.kind() == ErrorKind::Unsupported && offset > 0 => offset = 0,
                Err(error) if is_retryable(&error) && attempt < self.state().retry.attempts => {
                    attempt += 1;
                    let delay = self.state().retry.delay_before(attempt);
                    self.change(id, |job| {
                        job.snapshot.status = JobStatus::Retrying(attempt);
                        job.snapshot.bytes_per_second = 0.0;
                    });
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {}
                        signal = wait_for_stop(control) => {
                            return Ok(FileOutcome::Interrupted(signal));
                        }
                    }
                    size = current_size(request, source, size).await;
                    // The target can stop resuming during the job, such as an FTP server that
                    // refused `REST` for another upload meanwhile.
                    offset = if !can_resume(request.source.as_ref(), request.target.as_ref()) {
                        0
                    } else if !opened {
                        offset
                    } else {
                        match request.target.metadata(&path).await {
                            Ok(entry) => {
                                let existing = entry.size.unwrap_or(0);
                                size.map_or(existing, |size| existing.min(size))
                            }
                            Err(error) if error.kind() == ErrorKind::NotFound => 0,
                            Err(_) => offset,
                        }
                    };
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn verify(
        &self,
        id: JobId,
        request: &TransferRequest,
        file: &FileItem<'_>,
        path: &str,
        copied: u64,
    ) -> Result<()> {
        self.change(id, |job| {
            job.snapshot.status = JobStatus::Verifying;
            job.snapshot.bytes_per_second = 0.0;
        });
        let verification = verify_copy(
            request.source.as_ref(),
            file.source,
            request.target.as_ref(),
            path,
            copied,
        )
        .await?;
        self.change(id, |job| {
            job.snapshot.checksum = Some(
                job.snapshot
                    .checksum
                    .map_or(verification, |previous| previous.combine(verification)),
            );
            if verification.is_mismatch() {
                job.fresh.insert(file.target.to_string());
            } else {
                job.snapshot.status = JobStatus::Running;
            }
        });
        emit(
            &self.state(),
            TransferEvent::Verified {
                job: id,
                path: path.to_string(),
                verification,
            },
        );
        if verification.is_mismatch() {
            return Err(Error::new(ErrorKind::ChecksumMismatch, path));
        }
        Ok(())
    }

    async fn resolve(
        &self,
        id: JobId,
        request: &TransferRequest,
        file: &FileItem<'_>,
        resumable: bool,
        control: &watch::Receiver<Control>,
    ) -> Result<Resolution> {
        let file_system = request.target.as_ref();
        let (target, size) = (file.target, file.size);
        let partial = self
            .with_job(id, |job| job.partial.get(target).cloned())
            .flatten();
        if let Some(path) = partial {
            if self
                .with_job(id, |job| job.fresh.remove(target))
                .unwrap_or(false)
            {
                return Ok(Resolution::Copy { path, offset: 0 });
            }
            let offset = match file_system.metadata(&path).await {
                Ok(entry) => entry.size.unwrap_or(0),
                Err(error) if error.kind() == ErrorKind::NotFound => 0,
                Err(error) => return Err(error),
            };
            let offset = if size.is_some_and(|size| offset > size) {
                0
            } else {
                offset
            };
            return Ok(Resolution::Copy { path, offset });
        }
        let existing = match file_system.metadata(target).await {
            Ok(entry) => entry,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(Resolution::Created(target.to_string()));
            }
            Err(error) => return Err(error),
        };
        if existing.is_directory() {
            return Err(Error::new(ErrorKind::AlreadyExists, target));
        }
        let target_size = existing.size;
        let (policy, case_check, case_folders, run) = self
            .with_job(id, |job| {
                (
                    job.options.policy,
                    job.options.case_check,
                    job.options.case_folders,
                    job.run,
                )
            })
            .unwrap_or_default();
        let policy = policy.unwrap_or_else(|| self.state().policy);
        let replaces = matches!(
            policy,
            ConflictPolicy::Ask | ConflictPolicy::Overwrite | ConflictPolicy::Resume
        );
        // Writing the copy would empty the source before it is read.
        if replaces && is_same_file(request.source.as_ref(), file.source, file_system, target).await
        {
            return Err(Error::new(ErrorKind::SameFile, target));
        }
        let existing_name = match case_check {
            CaseCheck::Clash => Some(
                self.existing_name(id, file_system, target, file.levels + case_folders)
                    .await,
            ),
            CaseCheck::Probe if replaces => Some(
                self.existing_name(id, file_system, target, file.levels + case_folders)
                    .await,
            )
            .filter(|name| matches!(name, ExistingName::DiffersInCase(_))),
            CaseCheck::Probe | CaseCheck::Known => None,
        };
        let differs_in_case = matches!(existing_name, Some(ExistingName::DiffersInCase(_)));
        // Replacing a file under another name is never what the policy meant, so it asks.
        let policy = if differs_in_case && replaces {
            ConflictPolicy::Ask
        } else {
            policy
        };
        // Resuming continues a file of the same name, so a remembered answer to resume asks
        // before it would replace a file under another name.
        let case_answer = existing_name
            .is_some()
            .then(|| self.with_job(id, |job| job.case_answer).flatten())
            .flatten()
            .filter(|answer| !(differs_in_case && *answer == ConflictDecision::Resume));
        // Resuming continues a shorter copy of the source, so only a file known to be smaller
        // can be resumed.
        let shorter =
            matches!((target_size, size), (Some(existing), Some(size)) if existing < size);
        let equal = target_size.is_some() && target_size == size;
        let conflict = Conflict {
            job: id,
            target_path: target.to_string(),
            source_size: size.unwrap_or(0),
            target_size: target_size.unwrap_or(0),
            can_resume: resumable && shorter,
            existing_name,
            run,
        };
        let (decision, asked) = match (policy, case_answer) {
            (ConflictPolicy::Ask, Some(answer)) => (answer, false),
            (ConflictPolicy::Ask, None) => match self.ask(id, conflict.clone(), control).await {
                Ok(decision) => (decision, true),
                Err(signal) => return Ok(Resolution::Interrupted(signal)),
            },
            (ConflictPolicy::Overwrite, _) => (ConflictDecision::Overwrite, false),
            (ConflictPolicy::Skip, _) => (ConflictDecision::Skip, false),
            (ConflictPolicy::Resume, _) => (ConflictDecision::Resume, false),
            (ConflictPolicy::Rename, _) => (ConflictDecision::Rename, false),
        };
        // The existing file is another file, so resuming would append to it.
        let decision = match decision {
            ConflictDecision::Resume if differs_in_case => ConflictDecision::Overwrite,
            decision => decision,
        };
        // A remembered answer to resume asks before it would replace a file that is larger or
        // of unknown size. An answer to resume this very file never replaces it either.
        let decision = match decision {
            ConflictDecision::Resume if !shorter && !equal && !asked => {
                match self.ask(id, conflict, control).await {
                    Ok(decision) => decision,
                    Err(signal) => return Ok(Resolution::Interrupted(signal)),
                }
            }
            decision => decision,
        };
        Ok(match decision {
            ConflictDecision::Overwrite => Resolution::Copy {
                path: target.to_string(),
                offset: 0,
            },
            ConflictDecision::Skip => Resolution::Skip,
            ConflictDecision::Resume if !shorter => Resolution::Skip,
            // A smaller file is a copy that stopped early, so it is copied again where the
            // target cannot append.
            ConflictDecision::Resume if !resumable => Resolution::Copy {
                path: target.to_string(),
                offset: 0,
            },
            ConflictDecision::Resume => Resolution::Copy {
                path: target.to_string(),
                offset: target_size.unwrap_or(0),
            },
            ConflictDecision::Rename => Resolution::Created(free_name(file_system, target).await?),
        })
    }

    // Waits for the answer to the conflict; `Err` holds the signal that stopped the job meanwhile.
    async fn ask(
        &self,
        id: JobId,
        conflict: Conflict,
        control: &watch::Receiver<Control>,
    ) -> std::result::Result<ConflictDecision, Control> {
        let (sender, receiver) = oneshot::channel();
        let pending_case = conflict.existing_name.is_some();
        self.change(id, |job| {
            job.pending = Some(sender);
            job.pending_case = pending_case;
            job.snapshot.status = JobStatus::WaitingForDecision;
        });
        emit(&self.state(), TransferEvent::Conflict(conflict));
        let mut stop = control.clone();
        let decision = tokio::select! {
            decision = receiver => decision.ok(),
            signal = wait_for_cancel(&mut stop) => return Err(signal),
        };
        self.change(id, |job| job.snapshot.status = JobStatus::Running);
        decision.ok_or(Control::Cancel)
    }

    // Spelling

    // The levels are the folders of the copy and the file itself: a folder of the copy that
    // exists under another spelling holds a different file of the same name, too.
    async fn existing_name(
        &self,
        id: JobId,
        file_system: &dyn FileSystem,
        target: &str,
        levels: usize,
    ) -> ExistingName {
        let mut names = Vec::new();
        let mut base = target.to_string();
        for _ in 0..levels.max(1) {
            let Some(parent) = file_system.parent(&base) else {
                return ExistingName::Unknown;
            };
            names.push(file_system.file_name(&base).to_string());
            base = parent;
        }
        names.reverse();
        // Where the other spelling is not found, the target tells case apart, so the existing
        // file has exactly this name. This saves listing folders on most servers.
        let swapped_names: Vec<String> = names.iter().map(|name| swap_case(name)).collect();
        if swapped_names == names {
            return ExistingName::Same;
        }
        // The files of a folder share the answer, so the folder is asked once per run.
        let target_folder = file_system.parent(target).unwrap_or_default();
        if self
            .with_job(id, |job| {
                job.case_sensitive_folders.contains(&target_folder)
            })
            .unwrap_or(false)
        {
            return ExistingName::Same;
        }
        let Ok(swapped) = swapped_names
            .iter()
            .try_fold(base.clone(), |path, name| file_system.child(&path, name))
        else {
            return ExistingName::Unknown;
        };
        match file_system.metadata(&swapped).await {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                // Some targets fold ASCII letters only, so a miss for other letters says
                // nothing about the rest of the folder.
                if swaps_ascii_only(&names, &swapped_names) {
                    self.with_job(id, |job| job.case_sensitive_folders.insert(target_folder));
                }
                return ExistingName::Same;
            }
            Err(_) => return ExistingName::Unknown,
            Ok(_) => {}
        }
        let mut folder = base;
        for (index, name) in names.iter().enumerate() {
            let mut fresh = false;
            let existing = loop {
                let Some(listed) = self
                    .find_listed(id, file_system, &folder, name, fresh)
                    .await
                else {
                    return ExistingName::Unknown;
                };
                match listed {
                    Listed::Exact => break None,
                    Listed::Other(existing) => break Some(existing),
                    // A remembered listing may miss what others added since.
                    Listed::Missing if fresh => return ExistingName::Unknown,
                    Listed::Missing => fresh = true,
                }
            };
            let Some(existing) = existing else {
                folder = file_system.join(&folder, name);
                continue;
            };
            if index + 1 == names.len() {
                return ExistingName::DiffersInCase(existing);
            }
            let path = names[index + 1..]
                .iter()
                .fold(file_system.join(&folder, &existing), |path, rest| {
                    file_system.join(&path, rest)
                });
            return ExistingName::DiffersInCase(path);
        }
        ExistingName::Same
    }

    // Looks the name up in the remembered listing of the folder, so the listing is neither
    // copied nor searched entry by entry for each file.
    async fn find_listed(
        &self,
        id: JobId,
        file_system: &dyn FileSystem,
        folder: &str,
        name: &str,
        fresh: bool,
    ) -> Option<Listed> {
        if !fresh
            && let Some(listed) = self
                .with_job(id, |job| {
                    job.listings.get(folder).map(|listing| listing.find(name))
                })
                .flatten()
        {
            return Some(listed);
        }
        let mut listing = Listing::default();
        for entry in file_system.list(folder).await.ok()? {
            listing.add(entry.name);
        }
        let listed = listing.find(name);
        self.with_job(id, |job| {
            job.listings.insert(folder.to_string(), listing);
        });
        Some(listed)
    }

    // A new file or folder has exactly the name it was created with.
    fn remember_created(&self, id: JobId, file_system: &dyn FileSystem, path: &str) {
        let Some(parent) = file_system.parent(path) else {
            return;
        };
        let name = file_system.file_name(path).to_string();
        self.with_job(id, |job| {
            if let Some(listing) = job.listings.get_mut(&parent) {
                listing.add(name);
            }
        });
    }

    fn limiters(&self, direction: TransferDirection) -> Vec<&RateLimiter> {
        let mut limiters = Vec::new();
        if direction.downloads() {
            limiters.push(&self.inner.download_limit);
        }
        if direction.uploads() {
            limiters.push(&self.inner.upload_limit);
        }
        limiters
    }

    // State

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn ids(&self) -> Vec<JobId> {
        self.state()
            .jobs
            .iter()
            .map(|job| job.snapshot.id)
            .collect()
    }

    fn with_job<R>(&self, id: JobId, action: impl FnOnce(&mut Job) -> R) -> Option<R> {
        let mut state = self.state();
        state
            .jobs
            .iter_mut()
            .find(|job| job.snapshot.id == id)
            .map(action)
    }

    fn change(&self, id: JobId, action: impl FnOnce(&mut Job)) {
        self.update(id, action, true);
    }

    // Like `change`, but skips the event when the job was reported moments ago. The next
    // event carries the skipped values, and `finish` always reports the final state.
    fn progress(&self, id: JobId, action: impl FnOnce(&mut Job)) {
        self.update(id, action, false);
    }

    fn update(&self, id: JobId, action: impl FnOnce(&mut Job), always: bool) {
        let mut state = self.state();
        let Some(job) = state.jobs.iter_mut().find(|job| job.snapshot.id == id) else {
            return;
        };
        action(job);
        let now = Instant::now();
        let recent = job
            .last_emit
            .is_some_and(|last| now.duration_since(last) < PROGRESS_INTERVAL);
        if recent && !always {
            return;
        }
        job.last_emit = Some(now);
        let snapshot = job.snapshot.clone();
        emit(&state, TransferEvent::Updated(snapshot));
    }
}

// Progress

impl Progress {
    fn new() -> Self {
        Self {
            samples: VecDeque::new(),
            last_emit: None,
        }
    }

    fn record(&mut self, now: Instant, position: u64) -> f64 {
        self.samples.push_back((now, position));
        while self
            .samples
            .front()
            .is_some_and(|(time, _)| now.duration_since(*time) > SPEED_WINDOW)
        {
            self.samples.pop_front();
        }
        let Some((first_time, first_position)) = self.samples.front().copied() else {
            return 0.0;
        };
        let elapsed = now.duration_since(first_time).as_secs_f64();
        if elapsed < 0.05 {
            return 0.0;
        }
        let bytes = position.saturating_sub(first_position) as f64;
        bytes / elapsed
    }

    fn should_emit(&mut self, now: Instant) -> bool {
        if self
            .last_emit
            .is_some_and(|last| now.duration_since(last) < PROGRESS_INTERVAL)
        {
            return false;
        }
        self.last_emit = Some(now);
        true
    }
}

// Helpers

impl Item {
    fn target(&self) -> &str {
        match self {
            Self::Directory { target } | Self::File { target, .. } => target,
        }
    }
}

fn sorted(values: &HashSet<String>) -> Vec<String> {
    let mut values: Vec<String> = values.iter().cloned().collect();
    values.sort();
    values
}

fn sorted_pairs(values: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut values: Vec<(String, String)> = values
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    values.sort();
    values
}

fn emit(state: &State, event: TransferEvent) {
    if let Some(events) = &state.events {
        let _ = events.send(event);
    }
}

fn is_retryable(error: &Error) -> bool {
    matches!(error.kind(), ErrorKind::ConnectionFailed | ErrorKind::Other)
}

// Errors that concern one entry only, so the job goes on with the others and tries the entry
// again on the next run.
fn concerns_entry(error: &Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::NotFound
            | ErrorKind::PermissionDenied
            | ErrorKind::NotADirectory
            | ErrorKind::AlreadyExists
            | ErrorKind::InvalidName
            | ErrorKind::SameFile
            | ErrorKind::ChecksumMismatch
    )
}

// The number of files in the plan and their known size.
fn plan_size(plan: &[Item]) -> (usize, u64) {
    plan.iter().fold((0, 0), |(files, bytes), item| match item {
        Item::File { size, .. } => (files + 1, bytes + size.unwrap_or(0)),
        Item::Directory { .. } => (files, bytes),
    })
}

async fn wait_for_stop(control: &mut watch::Receiver<Control>) -> Control {
    loop {
        let current = *control.borrow_and_update();
        if current != Control::Run {
            return current;
        }
        if control.changed().await.is_err() {
            return Control::Cancel;
        }
    }
}

async fn wait_for_cancel(control: &mut watch::Receiver<Control>) -> Control {
    loop {
        if *control.borrow_and_update() == Control::Cancel {
            return Control::Cancel;
        }
        if control.changed().await.is_err() {
            return Control::Cancel;
        }
    }
}

fn job_name(request: &TransferRequest) -> String {
    if let Some(name) = &request.target_name {
        return name.clone();
    }
    let source = request.source.as_ref();
    let name = source.file_name(&request.source_path);
    if source.parent(&request.source_path).is_none()
        && !is_safe_name(name)
        && let Some(fallback) = source.root_name().and_then(|root| fallback_name(&root))
    {
        return fallback;
    }
    name.to_string()
}

#[derive(Default)]
struct Scan {
    plan: Vec<Item>,
    is_directory: bool,
    rejected: Vec<String>,
    unlisted: Vec<(Folder, Error)>,
}

async fn scan(
    request: &TransferRequest,
    target_root: &str,
    control: &watch::Receiver<Control>,
) -> Result<Option<Scan>> {
    let root = request.source.metadata(&request.source_path).await?;
    if !root.is_directory() {
        let item = Item::File {
            source: request.source_path.clone(),
            target: target_root.to_string(),
            size: root.size,
            modified: root.modified,
            levels: 1,
        };
        return Ok(Some(Scan {
            plan: vec![item],
            ..Scan::default()
        }));
    }
    let folder = Folder {
        source: request.source_path.clone(),
        target: target_root.to_string(),
        depth: 0,
    };
    let Some(mut found) = walk(request, vec![folder], control).await? else {
        return Ok(None);
    };
    found.plan.insert(
        0,
        Item::Directory {
            target: target_root.to_string(),
        },
    );
    Ok(Some(found))
}

// Lists the folders and the folders below them, level by level.
async fn walk(
    request: &TransferRequest,
    folders: Vec<Folder>,
    control: &watch::Receiver<Control>,
) -> Result<Option<Scan>> {
    let source = request.source.as_ref();
    let target = request.target.as_ref();
    let mut found = Scan {
        is_directory: true,
        ..Scan::default()
    };
    let mut pending = VecDeque::from(folders);
    while let Some(folder) = pending.pop_front() {
        if *control.borrow() != Control::Run {
            return Ok(None);
        }
        let mut entries = match source.list(&folder.source).await {
            Ok(entries) => entries,
            // Only the folder of the job must be readable, any other is listed again later.
            Err(error) if folder.depth > 0 && concerns_entry(&error) => {
                found.unlisted.push((folder, error));
                continue;
            }
            Err(error) => return Err(error),
        };
        crate::sort_entries(
            &mut entries,
            crate::SortKey::Name,
            crate::SortOrder::Ascending,
        );
        for entry in entries {
            let paths = source
                .child(&folder.source, &entry.name)
                .and_then(|source_path| {
                    target
                        .child(&folder.target, &entry.name)
                        .map(|target_path| (source_path, target_path))
                });
            let Ok((source_path, target_path)) = paths else {
                found
                    .rejected
                    .push(shown_child(source, &folder.source, &entry.name));
                continue;
            };
            if entry.is_directory() {
                if folder.depth >= MAX_DEPTH || entry.is_link {
                    continue;
                }
                found.plan.push(Item::Directory {
                    target: target_path.clone(),
                });
                pending.push_back(Folder {
                    source: source_path,
                    target: target_path,
                    depth: folder.depth + 1,
                });
            } else {
                found.plan.push(Item::File {
                    source: source_path,
                    target: target_path,
                    size: entry.size,
                    modified: entry.modified,
                    // The folder of the job, the folders below it and the file.
                    levels: folder.depth + 2,
                });
            }
        }
    }
    Ok(Some(found))
}

// A listing can lack the size, such as for a link on an FTP server, or hold an older one, such
// as for a log that grows, while the file itself knows it.
async fn current_size(request: &TransferRequest, source: &str, known: Option<u64>) -> Option<u64> {
    match request.source.metadata(source).await {
        Ok(entry) => entry.size.or(known),
        Err(_) => known,
    }
}

// `opened` runs once the target is open for writing, which is when it starts to change.
async fn copy_stream(
    request: &TransferRequest,
    stream: &Stream<'_>,
    control: &mut watch::Receiver<Control>,
    opened: &mut impl FnMut(),
    report: &mut impl FnMut(u64),
) -> Result<Outcome> {
    let Stream {
        source,
        target,
        offset,
        size,
        modified,
        limiters,
    } = *stream;
    let mut reader = request.source.open_read(source, offset).await?;
    let mut writer = request
        .target
        .open_write_sized(
            target,
            offset,
            size.map_or(0, |size| size.saturating_sub(offset)),
            modified,
        )
        .await?;
    opened();
    let mut buffer = vec![0; BUFFER_SIZE];
    let mut position = offset;
    report(position);
    loop {
        let chunk = limiters
            .iter()
            .fold(BUFFER_SIZE, |size, limiter| limiter.chunk_size(size));
        let read = tokio::select! {
            biased;
            signal = wait_for_stop(control) => {
                stop_writing(writer, request.target.as_ref()).await;
                return Ok(Outcome::Interrupted(signal));
            }
            read = reader.read(&mut buffer[..chunk]) => read.map_err(|error| Error::from_io(&error, source))?,
        };
        if read == 0 {
            break;
        }
        for limiter in limiters {
            tokio::select! {
                biased;
                signal = wait_for_stop(control) => {
                    stop_writing(writer, request.target.as_ref()).await;
                    return Ok(Outcome::Interrupted(signal));
                }
                () = limiter.acquire(read as u64) => {}
            }
        }
        writer
            .write_all(&buffer[..read])
            .await
            .map_err(|error| Error::from_io(&error, target))?;
        position += read as u64;
        report(position);
    }
    writer
        .shutdown()
        .await
        .map_err(|error| Error::from_io(&error, target))?;
    report(position);
    Ok(Outcome::Completed)
}

// A target that can append keeps the part written so far, so the next run continues it. On any
// other target, ending the write would store that part as the whole file, such as on WebDAV,
// where it completes the upload; dropping the writer abandons the upload instead.
async fn stop_writing(mut writer: Writer, target: &dyn FileSystem) {
    if target.can_append() {
        let _ = writer.shutdown().await;
    }
}

// Characters whose other case is longer, such as ß, stay as they are, since a target that
// ignores case matches them one to one.
fn swap_case(name: &str) -> String {
    name.chars()
        .map(|character| {
            let other: Vec<char> = if character.is_lowercase() {
                character.to_uppercase().collect()
            } else {
                character.to_lowercase().collect()
            };
            match other[..] {
                [swapped] => swapped,
                _ => character,
            }
        })
        .collect()
}

fn swaps_ascii_only(names: &[String], swapped_names: &[String]) -> bool {
    names.iter().zip(swapped_names).all(|(name, swapped)| {
        name.chars()
            .zip(swapped.chars())
            .all(|(character, other)| character == other || character.is_ascii())
    })
}

async fn free_name(file_system: &dyn FileSystem, path: &str) -> Result<String> {
    let name = file_system.file_name(path).to_string();
    let parent = file_system.parent(path).unwrap_or_default();
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_string(), format!(".{extension}")),
        _ => (name.clone(), String::new()),
    };
    for number in 1..10_000 {
        let candidate = file_system.join(&parent, &format!("{stem} ({number}){extension}"));
        match file_system.metadata(&candidate).await {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(candidate),
            Err(error) => return Err(error),
            Ok(_) => {}
        }
    }
    Err(Error::new(ErrorKind::AlreadyExists, path))
}

#[cfg(test)]
mod tests;
