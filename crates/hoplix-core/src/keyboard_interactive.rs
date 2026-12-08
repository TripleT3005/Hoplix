use std::sync::Arc;

use crate::{BoxFuture, Error, ErrorKind, Result};

// Constants

pub const PROMPT_CANCELLED: &str = "the sign-in was cancelled";
pub const PROMPT_UNAVAILABLE: &str = "the server asks for input that nobody can answer here";
const MAX_REQUESTS: usize = 16;
const MAX_ROUNDS: usize = 8;
const MAX_KEYBOARD_ATTEMPTS: usize = 3;
const MAX_TYPED_PASSWORD_ATTEMPTS: usize = 3;

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptField {
    pub text: String,
    pub echo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptRequest {
    pub host: String,
    pub jump: bool,
    pub name: String,
    pub instruction: String,
    pub fields: Vec<PromptField>,
    pub repeated: bool,
}

pub trait Prompter: Send + Sync {
    fn answer(&self, request: PromptRequest) -> BoxFuture<'_, Option<Vec<String>>>;
}

pub type SharedPrompter = Arc<dyn Prompter>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Methods {
    pub known: bool,
    pub password: bool,
    pub keyboard: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Success,
    Failure { methods: Methods, partial: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Done(Outcome),
    Ask {
        name: String,
        instruction: String,
        fields: Vec<PromptField>,
    },
}

pub(crate) trait AuthChannel: Send {
    fn probe(&mut self) -> BoxFuture<'_, Result<Outcome>>;

    fn primary(&mut self) -> BoxFuture<'_, Result<Outcome>>;

    fn password(&mut self, password: String) -> BoxFuture<'_, Result<Outcome>>;

    fn keyboard_start(&mut self) -> BoxFuture<'_, Result<Step>>;

    fn keyboard_respond(&mut self, answers: Vec<String>) -> BoxFuture<'_, Result<Step>>;
}

pub(crate) struct SignIn<'a> {
    pub label: &'a str,
    pub jump: bool,
    pub password: Option<&'a str>,
    pub prompter: Option<&'a SharedPrompter>,
    pub next: Option<NextSignIn<'a>>,
}

#[derive(Clone, Copy)]
pub(crate) struct NextSignIn<'a> {
    pub label: &'a str,
    pub password: Option<&'a str>,
}

struct Rounds<'a> {
    autofill: Option<&'a str>,
    autofill_rejected: bool,
    answered: Vec<Vec<PromptField>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    Primary,
    Password,
    Keyboard,
}

// Text

pub fn is_password_prompt(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    let text = text.strip_suffix(':').unwrap_or(&text).trim_end();
    if text == "password" {
        return true;
    }
    text.strip_suffix("'s password")
        .is_some_and(|owner| !owner.is_empty() && !owner.contains(char::is_whitespace))
}

// Bidirectional formatting characters let a server reorder how its text is displayed, for
// example to make a prompt look like a different question.
pub(crate) fn is_bidi_control(character: char) -> bool {
    matches!(
        character,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

pub(crate) fn clean_text(text: &str) -> String {
    text.chars()
        .filter(|&character| {
            !is_bidi_control(character)
                && (!character.is_control() || matches!(character, '\n' | '\t'))
        })
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn clean_fields(fields: &[PromptField]) -> Vec<PromptField> {
    fields
        .iter()
        .map(|field| PromptField {
            text: clean_text(&field.text),
            echo: field.echo,
        })
        .collect()
}

impl PromptRequest {
    fn new(
        sign_in: &SignIn<'_>,
        name: &str,
        instruction: &str,
        fields: Vec<PromptField>,
        repeated: bool,
    ) -> Self {
        Self {
            host: sign_in.label.to_string(),
            jump: sign_in.jump,
            name: clean_text(name),
            instruction: clean_text(instruction),
            fields,
            repeated,
        }
    }
}

// Signing in

fn failed(label: &str) -> Error {
    Error::new(ErrorKind::AuthenticationFailed, label)
}

pub(crate) async fn sign_in(channel: &mut impl AuthChannel, context: &SignIn<'_>) -> Result<()> {
    let offered = match channel.probe().await? {
        Outcome::Success => return Ok(()),
        Outcome::Failure { methods, .. } => methods,
    };
    let mut rounds = Rounds {
        autofill: context.password.filter(|password| !password.is_empty()),
        autofill_rejected: false,
        answered: Vec::new(),
    };
    let mut keyboard_attempts = 0;
    // Owner of the password the user typed last, so a typo can be corrected like with OpenSSH.
    let mut typed_for = None;
    let mut typed_attempts = 0;
    let (mut outcome, mut last) = match context.password {
        Some(password) if prefers_keyboard(password, offered) => {
            keyboard_attempts += 1;
            let outcome = keyboard(channel, context, &mut rounds).await?;
            (outcome, Last::Keyboard)
        }
        // An empty password means "ask when the server wants one", so it must never be sent.
        Some("") if offered.known && !offered.password => (channel.primary().await?, Last::Primary),
        Some(password) => {
            rounds.autofill = None;
            let password = if password.is_empty() {
                typed_for = Some(context.label);
                typed_attempts = 1;
                ask_password(context, context.label, false).await?
            } else {
                password.to_string()
            };
            let outcome = channel.password(password).await?;
            (outcome, Last::Password)
        }
        None => (channel.primary().await?, Last::Primary),
    };
    let mut password_used = last == Last::Password;
    let mut next_used = false;
    for _ in 0..MAX_ROUNDS {
        let Outcome::Failure { methods, partial } = outcome else {
            return Ok(());
        };
        let retry = last == Last::Keyboard && keyboard_attempts < MAX_KEYBOARD_ATTEMPTS;
        let retyped = typed_for.filter(|_| {
            last == Last::Password
                && !partial
                && methods.password
                && typed_attempts < MAX_TYPED_PASSWORD_ATTEMPTS
        });
        if methods.keyboard && (partial || retry) {
            keyboard_attempts += 1;
            outcome = keyboard(channel, context, &mut rounds).await?;
            last = Last::Keyboard;
        } else if let Some(owner) = retyped {
            typed_attempts += 1;
            let password = ask_password(context, owner, true).await?;
            outcome = channel.password(password).await?;
        } else if partial && methods.password {
            let saved = context
                .password
                .filter(|password| !password.is_empty() && !password_used);
            let next = context
                .next
                .and_then(|next| next.password)
                .filter(|password| !password.is_empty() && !next_used);
            typed_for = None;
            let password = match (saved, next) {
                (Some(password), _) => password.to_string(),
                (None, Some(password)) => {
                    next_used = true;
                    password.to_string()
                }
                (None, None) => {
                    let owner = context.next.map_or(context.label, |next| next.label);
                    typed_for = Some(owner);
                    typed_attempts = 1;
                    ask_password(context, owner, false).await?
                }
            };
            password_used = true;
            rounds.autofill = None;
            outcome = channel.password(password).await?;
            last = Last::Password;
        } else {
            return Err(failed(context.label));
        }
    }
    Err(failed(context.label))
}

async fn ask_password(context: &SignIn<'_>, owner: &str, repeated: bool) -> Result<String> {
    let Some(prompter) = context.prompter else {
        return Err(Error::new(
            ErrorKind::AuthenticationFailed,
            format!("{}: {PROMPT_UNAVAILABLE}", context.label),
        ));
    };
    let field = PromptField {
        text: format!("{owner}'s password:"),
        echo: false,
    };
    let request = PromptRequest::new(context, "", "", vec![field], repeated);
    match prompter.answer(request).await {
        Some(mut answers) if answers.len() == 1 => Ok(answers.remove(0)),
        Some(_) => Err(failed(context.label)),
        None => Err(Error::new(
            ErrorKind::AuthenticationFailed,
            format!("{}: {PROMPT_CANCELLED}", context.label),
        )),
    }
}

fn prefers_keyboard(password: &str, offered: Methods) -> bool {
    offered.known && offered.keyboard && (password.is_empty() || !offered.password)
}

async fn keyboard(
    channel: &mut impl AuthChannel,
    sign_in: &SignIn<'_>,
    rounds: &mut Rounds<'_>,
) -> Result<Outcome> {
    let mut filled = false;
    let mut unconfirmed = false;
    let mut step = channel.keyboard_start().await?;
    for _ in 0..MAX_REQUESTS {
        let (name, instruction, fields) = match step {
            Step::Done(outcome) => {
                if unconfirmed && matches!(outcome, Outcome::Failure { partial: false, .. }) {
                    rounds.autofill_rejected = true;
                }
                return Ok(outcome);
            }
            Step::Ask {
                name,
                instruction,
                fields,
            } => (name, instruction, fields),
        };
        if fields.is_empty() {
            step = channel.keyboard_respond(Vec::new()).await?;
            continue;
        }
        let fields = clean_fields(&fields);
        let repeated = rounds.answered.contains(&fields);
        let password_prompt = can_autofill(&fields);
        if unconfirmed {
            unconfirmed = false;
            rounds.autofill_rejected |= password_prompt;
        }
        let autofill = rounds
            .autofill
            .filter(|_| password_prompt && !filled && !rounds.autofill_rejected);
        let answers = if let Some(password) = autofill {
            filled = true;
            unconfirmed = true;
            vec![password.to_string()]
        } else {
            let Some(prompter) = sign_in.prompter else {
                return Err(Error::new(
                    ErrorKind::AuthenticationFailed,
                    format!("{}: {PROMPT_UNAVAILABLE}", sign_in.label),
                ));
            };
            let count = fields.len();
            let request =
                PromptRequest::new(sign_in, &name, &instruction, fields.clone(), repeated);
            match prompter.answer(request).await {
                Some(answers) if answers.len() == count => answers,
                Some(_) => return Err(failed(sign_in.label)),
                None => {
                    return Err(Error::new(
                        ErrorKind::AuthenticationFailed,
                        format!("{}: {PROMPT_CANCELLED}", sign_in.label),
                    ));
                }
            }
        };
        if !repeated {
            rounds.answered.push(fields);
        }
        step = channel.keyboard_respond(answers).await?;
    }
    Err(failed(sign_in.label))
}

fn can_autofill(fields: &[PromptField]) -> bool {
    matches!(fields, [field] if !field.echo && is_password_prompt(&field.text))
}

pub fn is_cancelled(error: &Error) -> bool {
    error.kind() == ErrorKind::AuthenticationFailed && error.detail().ends_with(PROMPT_CANCELLED)
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::*;
    use crate::test_support::test_password;

    // Mocks

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        Probe,
        Primary,
        Password(String),
        Start,
        Respond(Vec<String>),
    }

    struct Script {
        probe: Outcome,
        primary: Outcome,
        password: VecDeque<Outcome>,
        steps: VecDeque<Step>,
        calls: Vec<Call>,
    }

    impl Script {
        fn new(offered: Methods) -> Self {
            Self {
                probe: Outcome::Failure {
                    methods: offered,
                    partial: false,
                },
                primary: Outcome::Success,
                password: VecDeque::new(),
                steps: VecDeque::new(),
                calls: Vec::new(),
            }
        }

        fn next_step(&mut self) -> Step {
            self.steps
                .pop_front()
                .unwrap_or(Step::Done(Outcome::Failure {
                    methods: Methods::default(),
                    partial: false,
                }))
        }
    }

    impl AuthChannel for Script {
        fn probe(&mut self) -> BoxFuture<'_, Result<Outcome>> {
            self.calls.push(Call::Probe);
            let outcome = self.probe;
            Box::pin(async move { Ok(outcome) })
        }

        fn primary(&mut self) -> BoxFuture<'_, Result<Outcome>> {
            self.calls.push(Call::Primary);
            let outcome = self.primary;
            Box::pin(async move { Ok(outcome) })
        }

        fn password(&mut self, password: String) -> BoxFuture<'_, Result<Outcome>> {
            self.calls.push(Call::Password(password));
            let outcome = self.password.pop_front().unwrap_or(Outcome::Success);
            Box::pin(async move { Ok(outcome) })
        }

        fn keyboard_start(&mut self) -> BoxFuture<'_, Result<Step>> {
            self.calls.push(Call::Start);
            let step = self.next_step();
            Box::pin(async move { Ok(step) })
        }

        fn keyboard_respond(&mut self, answers: Vec<String>) -> BoxFuture<'_, Result<Step>> {
            self.calls.push(Call::Respond(answers));
            let step = self.next_step();
            Box::pin(async move { Ok(step) })
        }
    }

    struct Answers {
        replies: Mutex<VecDeque<Option<Vec<String>>>>,
        requests: Mutex<Vec<PromptRequest>>,
    }

    impl Answers {
        fn new(replies: Vec<Option<Vec<String>>>) -> Arc<Self> {
            Arc::new(Self {
                replies: Mutex::new(replies.into()),
                requests: Mutex::new(Vec::new()),
            })
        }

        fn requests(&self) -> Vec<PromptRequest> {
            self.requests.lock().expect("poisoned").clone()
        }
    }

    impl Prompter for Answers {
        fn answer(&self, request: PromptRequest) -> BoxFuture<'_, Option<Vec<String>>> {
            self.requests.lock().expect("poisoned").push(request);
            let reply = self.replies.lock().expect("poisoned").pop_front().flatten();
            Box::pin(async move { reply })
        }
    }

    const BOTH: Methods = Methods {
        known: true,
        password: true,
        keyboard: true,
    };
    const KEYBOARD: Methods = Methods {
        known: true,
        password: false,
        keyboard: true,
    };

    fn field(text: &str, echo: bool) -> PromptField {
        PromptField {
            text: text.to_string(),
            echo,
        }
    }

    fn ask(fields: Vec<PromptField>) -> Step {
        Step::Ask {
            name: String::new(),
            instruction: "Use your token\u{1b}[2J".to_string(),
            fields,
        }
    }

    fn partial(methods: Methods) -> Outcome {
        Outcome::Failure {
            methods,
            partial: true,
        }
    }

    fn shared(answers: &Arc<Answers>) -> SharedPrompter {
        Arc::clone(answers) as SharedPrompter
    }

    async fn run(
        script: &mut Script,
        password: Option<&str>,
        prompter: &SharedPrompter,
    ) -> Result<()> {
        let sign_in = SignIn {
            label: "demo@example.test",
            jump: false,
            password,
            prompter: Some(prompter),
            next: None,
        };
        super::sign_in(script, &sign_in).await
    }

    // Flows

    #[tokio::test]
    async fn a_key_with_partial_success_asks_for_the_code() {
        let mut script = Script::new(BOTH);
        script.primary = partial(KEYBOARD);
        script.steps = VecDeque::from([
            ask(vec![field("Verification code: ", false)]),
            Step::Done(Outcome::Success),
        ]);
        let code = test_password();
        let answers = Answers::new(vec![Some(vec![code.clone()])]);
        assert_eq!(run(&mut script, None, &shared(&answers)).await, Ok(()));
        assert!(
            script.calls
                == [
                    Call::Probe,
                    Call::Primary,
                    Call::Start,
                    Call::Respond(vec![code])
                ],
            "the code was not sent after the key"
        );
        let requests = answers.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].host, "demo@example.test");
        assert_eq!(requests[0].instruction, "Use your token[2J");
        assert_eq!(requests[0].fields, [field("Verification code:", false)]);
        assert!(!requests[0].repeated);
    }

    #[tokio::test]
    async fn the_saved_password_answers_a_password_prompt_once() {
        let password = test_password();
        let code = test_password();
        let mut script = Script::new(KEYBOARD);
        script.steps = VecDeque::from([
            ask(vec![field("Password: ", false)]),
            ask(vec![field("Password: ", false)]),
            ask(vec![field("Verification code: ", true)]),
            Step::Done(Outcome::Success),
        ]);
        let typed = test_password();
        let answers = Answers::new(vec![Some(vec![typed.clone()]), Some(vec![code.clone()])]);
        assert_eq!(
            run(&mut script, Some(&password), &shared(&answers)).await,
            Ok(())
        );
        assert!(
            script.calls
                == [
                    Call::Probe,
                    Call::Start,
                    Call::Respond(vec![password]),
                    Call::Respond(vec![typed]),
                    Call::Respond(vec![code]),
                ],
            "the saved password, the typed password and the code were not sent in order"
        );
        let repeated: Vec<bool> = answers.requests().iter().map(|r| r.repeated).collect();
        assert_eq!(repeated, [true, false]);
    }

    #[tokio::test]
    async fn the_saved_password_answers_again_after_a_wrong_code() {
        let password = test_password();
        let mut script = Script::new(KEYBOARD);
        let wrong = Outcome::Failure {
            methods: KEYBOARD,
            partial: false,
        };
        script.steps = VecDeque::from([
            ask(vec![field("Password: ", false)]),
            ask(vec![field("Verification code: ", false)]),
            Step::Done(wrong),
            ask(vec![field("Password: ", false)]),
            ask(vec![field("Verification code: ", false)]),
            Step::Done(Outcome::Success),
        ]);
        let (first, second) = (test_password(), test_password());
        let answers = Answers::new(vec![Some(vec![first.clone()]), Some(vec![second.clone()])]);
        assert_eq!(
            run(&mut script, Some(&password), &shared(&answers)).await,
            Ok(())
        );
        assert!(
            script.calls
                == [
                    Call::Probe,
                    Call::Start,
                    Call::Respond(vec![password.clone()]),
                    Call::Respond(vec![first]),
                    Call::Start,
                    Call::Respond(vec![password]),
                    Call::Respond(vec![second]),
                ],
            "the saved password was not sent again with each code"
        );
        let requests = answers.requests();
        assert_eq!(requests.len(), 2);
        assert!(
            requests
                .iter()
                .all(|request| request.fields == [field("Verification code:", false)])
        );
        let repeated: Vec<bool> = requests.iter().map(|r| r.repeated).collect();
        assert_eq!(repeated, [false, true]);
    }

    #[tokio::test]
    async fn a_rejected_saved_password_is_not_sent_again() {
        let password = test_password();
        let mut script = Script::new(KEYBOARD);
        let wrong = Outcome::Failure {
            methods: KEYBOARD,
            partial: false,
        };
        script.steps = VecDeque::from([
            ask(vec![field("Password: ", false)]),
            Step::Done(wrong),
            ask(vec![field("Password: ", false)]),
            Step::Done(wrong),
            ask(vec![field("Password: ", false)]),
            Step::Done(wrong),
        ]);
        let replies = (0..2).map(|_| Some(vec![test_password()])).collect();
        let answers = Answers::new(replies);
        let error = run(&mut script, Some(&password), &shared(&answers))
            .await
            .expect_err("signed in");
        assert_eq!(error.kind(), ErrorKind::AuthenticationFailed);
        let sent = script
            .calls
            .iter()
            .filter(|call| **call == Call::Respond(vec![password.clone()]))
            .count();
        assert_eq!(sent, 1);
        let requests = answers.requests();
        assert_eq!(requests.len(), MAX_KEYBOARD_ATTEMPTS - 1);
        assert!(requests.iter().all(|request| request.repeated));
    }

    #[tokio::test]
    async fn a_second_step_with_other_questions_is_no_repeat() {
        let mut script = Script::new(KEYBOARD);
        script.primary = partial(KEYBOARD);
        script.steps = VecDeque::from([
            ask(vec![field("Password: ", false)]),
            ask(vec![field("Verification code: ", false)]),
            ask(vec![field("Verification code: ", false)]),
            Step::Done(Outcome::Success),
        ]);
        let replies = (0..3).map(|_| Some(vec![test_password()])).collect();
        let answers = Answers::new(replies);
        assert_eq!(run(&mut script, None, &shared(&answers)).await, Ok(()));
        let repeated: Vec<bool> = answers.requests().iter().map(|r| r.repeated).collect();
        assert_eq!(repeated, [false, false, true]);
    }

    #[tokio::test]
    async fn the_password_method_is_used_when_offered() {
        let password = test_password();
        let mut script = Script::new(BOTH);
        let answers = Answers::new(Vec::new());
        assert_eq!(
            run(&mut script, Some(&password), &shared(&answers)).await,
            Ok(())
        );
        assert!(
            script.calls == [Call::Probe, Call::Password(password)],
            "the password method was not used"
        );
        assert!(answers.requests().is_empty());
    }

    #[tokio::test]
    async fn an_empty_password_goes_straight_to_the_prompts() {
        let empty = String::new();
        let code = test_password();
        let mut script = Script::new(BOTH);
        script.steps = VecDeque::from([
            ask(vec![field("Password: ", false)]),
            Step::Done(Outcome::Success),
        ]);
        let answers = Answers::new(vec![Some(vec![code.clone()])]);
        assert_eq!(
            run(&mut script, Some(&empty), &shared(&answers)).await,
            Ok(())
        );
        assert!(
            script.calls == [Call::Probe, Call::Start, Call::Respond(vec![code])],
            "the empty password was not skipped"
        );
    }

    #[tokio::test]
    async fn wrong_codes_are_asked_again_a_few_times() {
        let mut script = Script::new(BOTH);
        script.primary = partial(KEYBOARD);
        let wrong = Outcome::Failure {
            methods: KEYBOARD,
            partial: false,
        };
        script.steps = (0..MAX_KEYBOARD_ATTEMPTS)
            .flat_map(|_| [ask(vec![field("Code: ", false)]), Step::Done(wrong)])
            .collect();
        let replies = (0..MAX_KEYBOARD_ATTEMPTS)
            .map(|_| Some(vec![test_password()]))
            .collect();
        let answers = Answers::new(replies);
        let error = run(&mut script, None, &shared(&answers))
            .await
            .expect_err("signed in");
        assert_eq!(error.kind(), ErrorKind::AuthenticationFailed);
        assert!(!is_cancelled(&error));
        let requests = answers.requests();
        assert_eq!(requests.len(), MAX_KEYBOARD_ATTEMPTS);
        assert!(!requests[0].repeated);
        assert!(requests[1..].iter().all(|request| request.repeated));
    }

    #[tokio::test]
    async fn cancelling_stops_the_sign_in() {
        let mut script = Script::new(BOTH);
        script.primary = partial(KEYBOARD);
        script.steps = VecDeque::from([ask(vec![field("Code: ", false)])]);
        let answers = Answers::new(vec![None]);
        let error = run(&mut script, None, &shared(&answers))
            .await
            .expect_err("signed in");
        assert!(is_cancelled(&error));
        assert_eq!(script.calls, [Call::Probe, Call::Primary, Call::Start]);
    }

    #[tokio::test]
    async fn without_a_prompter_the_error_says_so() {
        let mut script = Script::new(KEYBOARD);
        script.primary = partial(KEYBOARD);
        script.steps = VecDeque::from([ask(vec![field("Code: ", false)])]);
        let sign_in = SignIn {
            label: "hop@bastion.test",
            jump: true,
            password: None,
            prompter: None,
            next: None,
        };
        let error = super::sign_in(&mut script, &sign_in)
            .await
            .expect_err("signed in");
        assert_eq!(
            error.detail(),
            format!("hop@bastion.test: {PROMPT_UNAVAILABLE}")
        );
    }

    #[tokio::test]
    async fn jump_hosts_are_named_and_empty_requests_answered_silently() {
        let mut script = Script::new(BOTH);
        script.primary = partial(KEYBOARD);
        script.steps = VecDeque::from([
            ask(Vec::new()),
            ask(vec![field("Code: ", false), field("User: ", true)]),
            Step::Done(Outcome::Success),
        ]);
        let answers = Answers::new(vec![Some(vec![test_password(), "demo".to_string()])]);
        let prompter = shared(&answers);
        let sign_in = SignIn {
            label: "hop@bastion.test",
            jump: true,
            password: None,
            prompter: Some(&prompter),
            next: None,
        };
        assert_eq!(super::sign_in(&mut script, &sign_in).await, Ok(()));
        assert!(
            script.calls[3] == Call::Respond(Vec::new()),
            "the empty request was not answered silently"
        );
        let request = &answers.requests()[0];
        assert!(request.jump);
        assert_eq!(request.host, "hop@bastion.test");
        assert_eq!(request.fields.len(), 2);
    }

    #[tokio::test]
    async fn wrong_answer_counts_and_plain_failures_fail() {
        let mut script = Script::new(BOTH);
        script.primary = partial(KEYBOARD);
        script.steps = VecDeque::from([ask(vec![field("Code: ", false)])]);
        let answers = Answers::new(vec![Some(Vec::new())]);
        assert!(run(&mut script, None, &shared(&answers)).await.is_err());

        let mut script = Script::new(BOTH);
        script.primary = Outcome::Failure {
            methods: BOTH,
            partial: false,
        };
        let answers = Answers::new(Vec::new());
        let error = run(&mut script, None, &shared(&answers))
            .await
            .expect_err("signed in");
        assert_eq!(error.detail(), "demo@example.test");
        assert_eq!(script.calls, [Call::Probe, Call::Primary]);
    }

    #[tokio::test]
    async fn a_partial_success_without_further_methods_fails() {
        let password = test_password();
        let mut script = Script::new(BOTH);
        script.password = VecDeque::from([partial(Methods {
            known: true,
            password: false,
            keyboard: false,
        })]);
        let answers = Answers::new(Vec::new());
        let error = run(&mut script, Some(&password), &shared(&answers))
            .await
            .expect_err("signed in");
        assert_eq!(error.kind(), ErrorKind::AuthenticationFailed);
        assert!(
            script.calls == [Call::Probe, Call::Password(password)],
            "more than the password was tried"
        );
    }

    const PASSWORD: Methods = Methods {
        known: true,
        password: true,
        keyboard: false,
    };

    #[tokio::test]
    async fn a_second_password_is_asked_for_after_a_partial_success() {
        let first = test_password();
        let second = test_password();
        let mut script = Script::new(PASSWORD);
        script.password = VecDeque::from([partial(PASSWORD), Outcome::Success]);
        let answers = Answers::new(vec![Some(vec![second.clone()])]);
        assert_eq!(
            run(&mut script, Some(&first), &shared(&answers)).await,
            Ok(())
        );
        assert!(
            script.calls == [Call::Probe, Call::Password(first), Call::Password(second)],
            "the second password was not sent after the first"
        );
        let requests = answers.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].host, "demo@example.test");
        assert_eq!(
            requests[0].fields,
            [field("demo@example.test's password:", false)]
        );
    }

    #[tokio::test]
    async fn a_key_with_a_partial_success_asks_for_the_password() {
        let typed = test_password();
        let mut script = Script::new(BOTH);
        script.primary = partial(PASSWORD);
        let answers = Answers::new(vec![Some(vec![typed.clone()])]);
        assert_eq!(run(&mut script, None, &shared(&answers)).await, Ok(()));
        assert!(
            script.calls == [Call::Probe, Call::Primary, Call::Password(typed)],
            "the typed password was not sent after the key"
        );
    }

    #[tokio::test]
    async fn the_second_password_can_be_cancelled_or_be_wrong() {
        let first = test_password();
        let mut script = Script::new(PASSWORD);
        script.password = VecDeque::from([partial(PASSWORD)]);
        let answers = Answers::new(vec![None]);
        let error = run(&mut script, Some(&first), &shared(&answers))
            .await
            .expect_err("signed in");
        assert!(is_cancelled(&error));

        let mut script = Script::new(PASSWORD);
        let wrong = Outcome::Failure {
            methods: PASSWORD,
            partial: false,
        };
        script.password = VecDeque::from([partial(PASSWORD), wrong, wrong, wrong]);
        let replies = (0..MAX_TYPED_PASSWORD_ATTEMPTS)
            .map(|_| Some(vec![test_password()]))
            .collect();
        let answers = Answers::new(replies);
        let error = run(&mut script, Some(&first), &shared(&answers))
            .await
            .expect_err("signed in");
        assert_eq!(error.kind(), ErrorKind::AuthenticationFailed);
        assert_eq!(answers.requests().len(), MAX_TYPED_PASSWORD_ATTEMPTS);

        let mut script = Script::new(PASSWORD);
        script.password = VecDeque::from([partial(PASSWORD)]);
        let sign_in = SignIn {
            label: "demo@example.test",
            jump: true,
            password: Some(&first),
            prompter: None,
            next: None,
        };
        let error = super::sign_in(&mut script, &sign_in)
            .await
            .expect_err("signed in");
        assert_eq!(
            error.detail(),
            format!("demo@example.test: {PROMPT_UNAVAILABLE}")
        );
    }

    #[tokio::test]
    async fn an_empty_password_is_asked_for_on_password_only_servers() {
        let empty = String::new();
        let typed = test_password();
        let mut script = Script::new(PASSWORD);
        let answers = Answers::new(vec![Some(vec![typed.clone()])]);
        assert_eq!(
            run(&mut script, Some(&empty), &shared(&answers)).await,
            Ok(())
        );
        assert!(
            script.calls == [Call::Probe, Call::Password(typed)],
            "the typed password was not sent instead of the empty one"
        );
        let requests = answers.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].fields,
            [field("demo@example.test's password:", false)]
        );

        let mut script = Script::new(PASSWORD);
        let answers = Answers::new(vec![None]);
        let error = run(&mut script, Some(&empty), &shared(&answers))
            .await
            .expect_err("signed in");
        assert!(is_cancelled(&error));
        assert_eq!(script.calls, [Call::Probe]);
    }

    #[tokio::test]
    async fn a_typed_password_can_be_corrected_a_few_times() {
        let empty = String::new();
        let wrong = Outcome::Failure {
            methods: PASSWORD,
            partial: false,
        };
        let typed: Vec<String> = (0..MAX_TYPED_PASSWORD_ATTEMPTS)
            .map(|_| test_password())
            .collect();
        let mut script = Script::new(PASSWORD);
        script.password = VecDeque::from([wrong, wrong, Outcome::Success]);
        let answers = Answers::new(typed.iter().map(|text| Some(vec![text.clone()])).collect());
        assert_eq!(
            run(&mut script, Some(&empty), &shared(&answers)).await,
            Ok(())
        );
        let mut expected = vec![Call::Probe];
        expected.extend(typed.iter().cloned().map(Call::Password));
        assert!(
            script.calls == expected,
            "the typed passwords were not sent in order"
        );
        let repeated: Vec<bool> = answers.requests().iter().map(|r| r.repeated).collect();
        assert_eq!(repeated, [false, true, true]);

        let mut script = Script::new(PASSWORD);
        script.password = VecDeque::from([wrong; MAX_TYPED_PASSWORD_ATTEMPTS + 1]);
        let answers = Answers::new(typed.iter().map(|text| Some(vec![text.clone()])).collect());
        let error = run(&mut script, Some(&empty), &shared(&answers))
            .await
            .expect_err("signed in");
        assert_eq!(error.kind(), ErrorKind::AuthenticationFailed);
        assert_eq!(answers.requests().len(), MAX_TYPED_PASSWORD_ATTEMPTS);
    }

    #[tokio::test]
    async fn a_rejected_stored_password_is_not_retried() {
        let saved = test_password();
        let mut script = Script::new(PASSWORD);
        script.password = VecDeque::from([Outcome::Failure {
            methods: PASSWORD,
            partial: false,
        }]);
        let answers = Answers::new(vec![Some(vec![test_password()])]);
        let error = run(&mut script, Some(&saved), &shared(&answers))
            .await
            .expect_err("signed in");
        assert_eq!(error.kind(), ErrorKind::AuthenticationFailed);
        assert!(
            script.calls == [Call::Probe, Call::Password(saved)],
            "the stored password was retried"
        );
        assert!(answers.requests().is_empty());
    }

    #[tokio::test]
    async fn an_empty_password_is_never_sent_to_servers_without_passwords() {
        let empty = String::new();
        let mut script = Script::new(Methods {
            known: true,
            password: false,
            keyboard: false,
        });
        script.primary = Outcome::Failure {
            methods: Methods::default(),
            partial: false,
        };
        let answers = Answers::new(Vec::new());
        let error = run(&mut script, Some(&empty), &shared(&answers))
            .await
            .expect_err("signed in");
        assert_eq!(error.kind(), ErrorKind::AuthenticationFailed);
        assert_eq!(script.calls, [Call::Probe, Call::Primary]);
        assert!(answers.requests().is_empty());
    }

    // Text

    #[test]
    fn password_prompts_are_recognised_strictly() {
        for text in [
            "Password:",
            "password: ",
            " PASSWORD",
            "demo@host's password: ",
        ] {
            assert!(is_password_prompt(text), "{text:?}");
        }
        for text in [
            "One-time password:",
            "Verification code:",
            "New password:",
            "demo user's password:",
            "'s password:",
        ] {
            assert!(!is_password_prompt(text), "{text:?}");
        }
        assert_eq!(clean_text("a\u{7}b\n\tc\r\n"), "ab\n\tc");
        assert_eq!(clean_text("Pass\u{202E}drow\u{2066}:\u{200F}"), "Passdrow:");
    }
}
