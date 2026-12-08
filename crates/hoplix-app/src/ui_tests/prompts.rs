use hoplix_core::{
    Conflict, Error, ErrorKind, ExistingName, JobId, JobSnapshot, JobStatus, PromptField,
    PromptRequest,
};
use iced::futures::channel::oneshot;
use iced::keyboard::key::Named;

use super::*;
use crate::app::Dialog;
use crate::prompts::{PromptDialog, PromptMessage};

// Helpers

type Answer = oneshot::Receiver<Option<Vec<String>>>;

fn request(host: &str, jump: bool, fields: &[(&str, bool)]) -> PromptRequest {
    PromptRequest {
        host: host.to_string(),
        jump,
        name: String::new(),
        instruction: "Open your authenticator app".to_string(),
        fields: fields
            .iter()
            .map(|(text, echo)| PromptField {
                text: (*text).to_string(),
                echo: *echo,
            })
            .collect(),
        repeated: false,
    }
}

fn ask(harness: &mut Harness, request: PromptRequest) -> Answer {
    let (dialog, answer) = PromptDialog::new(request);
    harness.send(Message::Prompt(PromptMessage::Requested(Box::new(dialog))));
    answer
}

fn answered(answer: &mut Answer) -> Option<Option<Vec<String>>> {
    answer.try_recv().expect("the prompt was dropped")
}

// Dialogs

#[test]
fn prompts_show_the_server_text_and_return_the_answers() {
    let mut harness = Harness::new("prompt-answers");
    let fields = [("Verification code: ", false), ("Device name: ", true)];
    let mut answer = ask(
        &mut harness,
        request("demo@files.example.test", false, &fields),
    );
    assert!(matches!(harness.app.dialog, Some(Dialog::Prompt(_))));
    assert!(harness.has("demo@files.example.test asks for sign-in details"));
    assert!(harness.has("Open your authenticator app"));
    assert!(harness.has("Verification code:"));
    assert!(harness.has("Device name:"));
    assert!(harness.contains("Hoplix does not save the answers"));
    assert!(!harness.contains("Save"));

    let code = test_password();
    harness.type_text(&code);
    let inputs = harness.inputs();
    let device = inputs[inputs.len() - 1];
    harness.fill_at(device.center(), "laptop");
    assert!(answer.try_recv().expect("dropped").is_none());
    harness.click("Sign in");
    assert!(harness.app.dialog.is_none());
    assert!(
        answered(&mut answer) == Some(Some(vec![code.clone(), "laptop".to_string()])),
        "the answers did not arrive in order"
    );
    assert!(!harness.contains(&code));
}

#[test]
fn repeated_questions_say_the_answer_was_not_accepted() {
    let mut harness = Harness::new("prompt-repeated");
    let hint = "The server did not accept the answer and asks again.";
    let mut first = ask(
        &mut harness,
        request("demo@files.example.test", false, &[("Password:", false)]),
    );
    assert!(harness.has("demo@files.example.test asks for sign-in details"));
    assert!(!harness.contains(hint));
    harness.click("Cancel");
    assert_eq!(answered(&mut first), Some(None));

    let mut again = request("demo@files.example.test", false, &[("Password:", false)]);
    again.repeated = true;
    let mut second = ask(&mut harness, again);
    assert!(harness.has(hint));
    assert!(harness.has("Password:"));
    harness.click("Cancel");
    assert_eq!(answered(&mut second), Some(None));
}

#[test]
fn a_code_asked_again_after_a_wrong_code_shows_the_hint() {
    let mut harness = Harness::new("prompt-code-again");
    let hint = "The server did not accept the answer and asks again.";
    let code = [("Verification code: ", false)];
    let mut first = ask(
        &mut harness,
        request("demo@files.example.test", false, &code),
    );
    assert!(!harness.contains(hint));
    let wrong = test_password();
    harness.type_text(&wrong);
    harness.key(Named::Enter);
    assert!(
        answered(&mut first) == Some(Some(vec![wrong])),
        "the first code did not arrive"
    );
    assert!(harness.app.dialog.is_none());

    let mut again = request("demo@files.example.test", false, &code);
    again.repeated = true;
    let mut second = ask(&mut harness, again);
    assert!(harness.has(hint));
    assert!(harness.has("Verification code:"));
    assert!(!harness.has("Password:"));
    let right = test_password();
    harness.type_text(&right);
    harness.click("Sign in");
    assert!(
        answered(&mut second) == Some(Some(vec![right])),
        "the second code did not arrive"
    );
}

#[test]
fn jump_host_prompts_name_the_hop_and_enter_confirms() {
    let mut harness = Harness::new("prompt-jump");
    let mut answer = ask(
        &mut harness,
        request("hop@bastion.example.test:2222", true, &[("Code:", false)]),
    );
    assert!(harness.has("The jump host hop@bastion.example.test:2222 asks for sign-in details"));
    let code = short_test_password();
    harness.type_text(&code);
    harness.key(Named::Enter);
    assert!(
        answered(&mut answer) == Some(Some(vec![code])),
        "the code was not answered"
    );
}

#[test]
fn cancelling_answers_nothing_and_queued_prompts_follow() {
    let mut harness = Harness::new("prompt-cancel");
    let mut first = ask(
        &mut harness,
        request("demo@one.test", false, &[("Code:", false)]),
    );
    let mut second = ask(
        &mut harness,
        request("demo@two.test", false, &[("Code:", false)]),
    );
    assert!(harness.has("demo@one.test asks for sign-in details"));
    assert!(!harness.has("demo@two.test asks for sign-in details"));
    harness.click("Cancel");
    assert_eq!(answered(&mut first), Some(None));
    assert!(harness.has("demo@two.test asks for sign-in details"));
    harness.key(Named::Escape);
    if harness.app.dialog.is_some() {
        harness.click("Cancel");
    }
    assert_eq!(answered(&mut second), Some(None));
    assert!(harness.app.dialog.is_none());
}

#[test]
fn prompts_wait_for_an_open_dialog() {
    let mut harness = Harness::new("prompt-wait");
    harness.app.dialog = Some(Dialog::NewSiteFolder {
        parent: String::new(),
        name: String::new(),
    });
    let mut answer = ask(
        &mut harness,
        request("demo@files.example.test", false, &[("Code:", false)]),
    );
    assert!(matches!(
        harness.app.dialog,
        Some(Dialog::NewSiteFolder { .. })
    ));
    harness.send(Message::DialogCancelled);
    assert!(matches!(harness.app.dialog, Some(Dialog::Prompt(_))));
    harness.click("Cancel");
    assert_eq!(answered(&mut answer), Some(None));
}

fn conflict_arrives(harness: &mut Harness, job: JobId) {
    harness.app.transfer_jobs.push(JobSnapshot {
        id: job,
        name: format!("{job}.txt"),
        source_path: format!("/local/{job}.txt"),
        target_path: format!("/srv/{job}.txt"),
        is_directory: false,
        status: JobStatus::WaitingForDecision,
        transferred: 0,
        existing_bytes: 0,
        total: Some(2),
        files_done: 0,
        files_total: Some(1),
        skipped: 0,
        rejected: Vec::new(),
        bytes_per_second: 0.0,
        current_file: None,
        checksum: None,
        elapsed: Duration::ZERO,
    });
    harness.send(Message::TransferEvent(TransferEvent::Conflict(Conflict {
        job,
        target_path: format!("/srv/{job}.txt"),
        source_size: 2,
        target_size: 1,
        can_resume: false,
        existing_name: None,
        run: job,
    })));
}

fn shows_conflict(harness: &Harness, job: JobId) -> bool {
    matches!(&harness.app.dialog, Some(Dialog::Conflict { conflict, .. }) if conflict.job == job)
}

#[test]
fn conflicts_and_server_keys_wait_for_an_open_dialog() {
    let mut harness = Harness::new("conflict-wait");
    harness.click("New folder");
    assert!(matches!(harness.app.dialog, Some(Dialog::NewFolder { .. })));
    conflict_arrives(&mut harness, 1);
    let error =
        Error::new(ErrorKind::UnknownHostKey, "SHA256:abc").at_address("new.example.test", 22);
    harness.send(Message::Connected(Err(error)));
    assert!(matches!(harness.app.dialog, Some(Dialog::NewFolder { .. })));

    harness.key(Named::Escape);
    assert!(matches!(harness.app.dialog, Some(Dialog::HostKey { .. })));
    harness.key(Named::Escape);
    assert!(shows_conflict(&harness, 1));
    harness.click("Skip");
    assert!(harness.app.dialog.is_none());
    assert!(harness.app.conflicts.is_empty());
}

#[test]
fn a_dialog_that_appears_by_itself_closes_menus_and_the_palette() {
    let mut harness = Harness::start("conflict-menu", Layout::Modern, |root| {
        write_files(&root.data(), &["a.txt"]);
    });
    let toolbar = harness.find_all("Rename").len();
    harness.right_click("a.txt");
    assert!(harness.app.menu.is_some());
    assert_eq!(harness.find_all("Rename").len(), toolbar + 1);
    conflict_arrives(&mut harness, 1);
    assert!(shows_conflict(&harness, 1));
    assert!(harness.app.menu.is_none());
    assert_eq!(harness.find_all("Rename").len(), toolbar);

    harness.key(Named::Escape);
    assert!(harness.app.dialog.is_none());
    harness.shortcut("k", Modifiers::CTRL);
    assert!(harness.app.palette.is_some());
    conflict_arrives(&mut harness, 2);
    assert!(shows_conflict(&harness, 2));
    assert!(harness.app.palette.is_none());
    harness.key(Named::Enter);
    assert!(harness.app.dialog.is_none());
}

#[test]
fn conflicts_offer_resume_only_where_it_works() {
    let mut harness = Harness::new("prompt-resume");
    let cases = [
        (true, None, true),
        (false, None, false),
        (true, Some(ExistingName::Same), true),
        (true, Some(ExistingName::Unknown), true),
        // Resuming would append to another file.
        (
            true,
            Some(ExistingName::DiffersInCase("A.bin".to_string())),
            false,
        ),
    ];
    for (can_resume, existing_name, offered) in cases {
        harness.app.dialog = Some(Dialog::Conflict {
            conflict: Conflict {
                job: 1,
                target_path: "/srv/a.bin".to_string(),
                source_size: 10,
                target_size: 4,
                can_resume,
                existing_name: existing_name.clone(),
                run: 1,
            },
            apply_to_all: false,
        });
        assert!(harness.has("Overwrite"));
        assert_eq!(harness.has("Resume"), offered, "{existing_name:?}");
        harness.app.dialog = None;
    }
}

#[test]
fn conflicts_name_spellings_that_differ_only_in_case() {
    let mut harness = Harness::new("prompt-case");
    let mut show = |existing_name: Option<ExistingName>| {
        let spelling_conflict = existing_name.is_some();
        harness.app.dialog = Some(Dialog::Conflict {
            conflict: Conflict {
                job: 1,
                target_path: "/srv/Report.txt".to_string(),
                source_size: 10,
                target_size: 4,
                can_resume: false,
                existing_name,
                run: 1,
            },
            apply_to_all: false,
        });
        let hints = [
            harness
                .contains("is named “report.txt”: the names differ only in upper and lower case"),
            harness.contains("may have a name that differs only in upper and lower case"),
        ];
        assert!(harness.has("Overwrite"));
        // Spelling conflicts get an answer for all of their own.
        let spelling =
            harness.has("Do this for all further upper and lower case conflicts in this transfer");
        assert_ne!(harness.has("Do this for all further conflicts"), spelling);
        assert_eq!(spelling, spelling_conflict);
        hints
    };
    assert_eq!(
        show(Some(ExistingName::DiffersInCase("report.txt".to_string()))),
        [true, false]
    );
    assert_eq!(show(Some(ExistingName::Unknown)), [false, true]);
    assert_eq!(show(Some(ExistingName::Same)), [false, false]);
    assert_eq!(show(None), [false, false]);
}
