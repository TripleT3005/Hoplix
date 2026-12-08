use std::time::{Duration, UNIX_EPOCH};

use hoplix_core::update::CURRENT_VERSION;
use hoplix_core::{ChecksumMode, MAX_HISTORY_LIMIT, SecretBackend, shown_name};
use iced::widget::{
    Column, Container, Space, button, checkbox, column, container, pick_list, responsive, row,
    rule, scrollable, text, text_input,
};
use iced::{Alignment, Element, Length};

use crate::app::{Hoplix, Message};
use crate::commands::Action;
use crate::edits::EditMessage;
use crate::file_list::{ListMessage, OptionalColumn};
use crate::i18n::Strings;
use crate::local_time;
use crate::preview::{LIMIT_CHOICES, PreviewMessage};
use crate::settings::{
    Layout, MAX_PARALLEL_TRANSFERS, MAX_RETRY_ATTEMPTS, MAX_RETRY_DELAY, MIN_RETRY_DELAY, RateUnit,
    SpeedLimit, ThemePreference,
};
use crate::settings_navigation::{NavigationMessage, PAGE_PADDING, Section};
use crate::theme;
use crate::transfer_settings::TransferSetting;
use crate::ui::{self, Choice, accent};
use crate::updates::{CheckState, UpdateMessage};

// Constants

pub use crate::settings_navigation::SCROLL_ID;
pub const SECRETS_PICKER_ID: &str = "settings-secrets";
const CONTENT_WIDTH: f32 = 780.0;
const NAVIGATION_WIDTH: f32 = 200.0;
const NAVIGATION_MIN_WIDTH: f32 = 900.0;
const LABEL_WIDTH: f32 = 160.0;
const PICKER_WIDTH: f32 = 380.0;
const ACCENT_EDITOR_WIDTH: f32 = 460.0;
const ROW_SPACING: f32 = 12.0;
const STACKED_SPACING: f32 = 6.0;
const STACK_MAX_WIDTH: f32 = 720.0;
const AMOUNT_WIDTH: f32 = 140.0;
const UNIT_WIDTH: f32 = 110.0;
const HINT_SIZE: u32 = 13;
const HISTORY_LIMITS: [usize; 7] = [100, 250, 500, 1000, 2500, 5000, MAX_HISTORY_LIMIT];

// Page

pub fn view(app: &Hoplix) -> Element<'_, Message> {
    responsive(move |size| {
        let wide = size.width >= NAVIGATION_MIN_WIDTH;
        let top = if wide {
            Space::new().into()
        } else {
            picker(app)
        };
        let side = if wide {
            navigation(app)
        } else {
            Space::new().into()
        };
        let stacked = size.width < STACK_MAX_WIDTH;
        column![top, row![side, page(app, stacked)].height(Length::Fill)].into()
    })
    .into()
}

fn page(app: &Hoplix, stacked: bool) -> Element<'_, Message> {
    let content = column![
        text(app.strings.get("settings.title")).size(24),
        general(app, stacked),
        transfers(app, stacked),
        connections(app, stacked),
        passwords(app, stacked),
        editor(app, stacked),
        preview(app, stacked),
        ui::shortcut_settings::view(app, stacked),
        updates(app, stacked),
    ]
    .spacing(32)
    .max_width(CONTENT_WIDTH);

    scrollable(
        container(content)
            .padding(PAGE_PADDING)
            .width(Length::Fill)
            .center_x(Length::Fill),
    )
    .id(SCROLL_ID)
    .on_scroll(|viewport| Message::SettingsNavigation(NavigationMessage::Scrolled(viewport)))
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

// Navigation

fn navigation(app: &Hoplix) -> Element<'_, Message> {
    let active = app.settings_navigation.active;
    let entries = Section::ALL.map(|section| {
        button(text(app.strings.get(section.title_key())))
            .width(Length::Fill)
            .padding([6, 10])
            .style(move |theme, status| theme::navigation_entry(theme, status, section == active))
            .on_press(Message::SettingsNavigation(NavigationMessage::Jump(
                section,
            )))
            .into()
    });
    row![
        scrollable(
            Column::with_children(entries)
                .spacing(2)
                .padding([PAGE_PADDING, 12.0]),
        )
        .width(NAVIGATION_WIDTH)
        .height(Length::Fill),
        rule::vertical(1),
    ]
    .into()
}

fn picker(app: &Hoplix) -> Element<'_, Message> {
    let sections: Vec<Choice<Section>> = Section::ALL
        .into_iter()
        .map(|value| Choice {
            value,
            label: app.strings.get(value.title_key()).to_string(),
        })
        .collect();
    let current = selected(&sections, &app.settings_navigation.active);
    column![
        container(
            container(
                pick_list(sections, current, |choice| {
                    Message::SettingsNavigation(NavigationMessage::Jump(choice.value))
                })
                .width(Length::Fill),
            )
            .max_width(CONTENT_WIDTH),
        )
        .padding([12.0, PAGE_PADDING])
        .width(Length::Fill)
        .center_x(Length::Fill),
        rule::horizontal(1),
    ]
    .into()
}

// Sections

fn general(app: &Hoplix, stacked: bool) -> Element<'_, Message> {
    let strings = &app.strings;

    let themes: Vec<Choice<ThemePreference>> = ThemePreference::ALL
        .into_iter()
        .map(|value| Choice {
            value,
            label: strings
                .get(match value {
                    ThemePreference::System => "settings.theme.system",
                    ThemePreference::Light => "settings.theme.light",
                    ThemePreference::Dark => "settings.theme.dark",
                })
                .to_string(),
        })
        .collect();
    let selected_theme = selected(&themes, &app.settings.theme);

    let mut languages = vec![Choice {
        value: None,
        label: strings.get("settings.language.system").to_string(),
    }];
    languages.extend(app.languages.iter().map(|language| Choice {
        value: Some(language.code.clone()),
        label: language.name.clone(),
    }));
    let selected_language = selected(&languages, &app.settings.language);

    let layouts: Vec<Choice<Layout>> = Layout::ALL
        .into_iter()
        .map(|value| Choice {
            value,
            label: strings
                .get(match value {
                    Layout::Modern => "settings.layout.modern",
                    Layout::Classic => "settings.layout.classic",
                })
                .to_string(),
        })
        .collect();
    let selected_layout = selected(&layouts, &app.settings.layout);

    let mut rows = vec![
        setting(
            strings.get("settings.theme"),
            pick_list(themes, selected_theme, |choice| {
                Message::ThemeSelected(choice.value)
            })
            .width(Length::Fill)
            .into(),
        ),
        field(strings.get("settings.accent"), accent::swatches(app)),
    ];
    if app.accent_editor.open {
        rows.push(checkbox_row(
            container(accent::editor(app))
                .max_width(ACCENT_EDITOR_WIDTH)
                .into(),
        ));
    }
    rows.extend([
        setting(
            strings.get("settings.language"),
            pick_list(languages, selected_language, |choice| {
                Message::LanguageSelected(choice.value)
            })
            .width(Length::Fill)
            .into(),
        ),
        setting(
            strings.get("settings.layout"),
            pick_list(layouts, selected_layout, |choice| {
                Message::LayoutSelected(choice.value)
            })
            .width(Length::Fill)
            .into(),
        ),
        checkbox_row(
            checkbox(app.settings.show_permissions)
                .label(strings.get("settings.column.permissions"))
                .on_toggle(|shown| {
                    Message::List(ListMessage::ColumnToggled(
                        OptionalColumn::Permissions,
                        shown,
                    ))
                })
                .into(),
        ),
        checkbox_row(
            checkbox(app.settings.show_owner)
                .label(strings.get("settings.column.owner"))
                .on_toggle(|shown| {
                    Message::List(ListMessage::ColumnToggled(OptionalColumn::Owner, shown))
                })
                .into(),
        ),
    ]);
    section(strings, Section::General, stacked, rows)
}

fn transfers(app: &Hoplix, stacked: bool) -> Element<'_, Message> {
    let strings = &app.strings;
    let settings = &app.settings;
    section(
        strings,
        Section::Transfers,
        stacked,
        vec![
            setting(
                strings.get("settings.parallel_transfers"),
                pick_list(
                    (1..=MAX_PARALLEL_TRANSFERS).collect::<Vec<usize>>(),
                    Some(settings.parallel_transfers),
                    |count| Message::TransferSetting(TransferSetting::Parallel(count)),
                )
                .width(Length::Fill)
                .into(),
            ),
            setting(
                strings.get("settings.parallel_downloads"),
                direction_picker(
                    strings,
                    settings.parallel_downloads,
                    TransferSetting::Downloads,
                ),
            ),
            setting(
                strings.get("settings.parallel_uploads"),
                direction_picker(strings, settings.parallel_uploads, TransferSetting::Uploads),
            ),
            setting(
                strings.get("settings.download_limit"),
                speed_limit(
                    strings,
                    settings.download_limit,
                    TransferSetting::DownloadLimit,
                    TransferSetting::DownloadUnit,
                ),
            ),
            setting(
                strings.get("settings.upload_limit"),
                speed_limit(
                    strings,
                    settings.upload_limit,
                    TransferSetting::UploadLimit,
                    TransferSetting::UploadUnit,
                ),
            ),
            hint(strings.get("settings.transfers.hint")),
            setting(
                strings.get("settings.checksum"),
                checksum_picker(strings, settings.checksum),
            ),
            hint(strings.get("settings.checksum.hint")),
            checkbox_row(
                checkbox(settings.restore_transfers)
                    .label(strings.get("settings.restore_transfers"))
                    .on_toggle(|value| {
                        Message::TransferSetting(TransferSetting::RestoreTransfers(value))
                    })
                    .into(),
            ),
            hint(strings.get("settings.restore_transfers.hint")),
            checkbox_row(
                checkbox(settings.history_enabled)
                    .label(strings.get("settings.history"))
                    .on_toggle(|value| Message::TransferSetting(TransferSetting::History(value)))
                    .into(),
            ),
            setting(
                strings.get("settings.history_limit"),
                pick_list(
                    history_limits(settings.history_limit),
                    Some(settings.history_limit),
                    |limit| Message::TransferSetting(TransferSetting::HistoryLimit(limit)),
                )
                .width(Length::Fill)
                .into(),
            ),
            hint(strings.get("settings.history.hint")),
        ],
    )
}

fn checksum_picker(strings: &Strings, current: ChecksumMode) -> Element<'_, Message> {
    let modes: Vec<Choice<ChecksumMode>> = ChecksumMode::ALL
        .into_iter()
        .map(|value| Choice {
            value,
            label: strings
                .get(match value {
                    ChecksumMode::Off => "settings.checksum.off",
                    ChecksumMode::WhenSupported => "settings.checksum.supported",
                })
                .to_string(),
        })
        .collect();
    let current = selected(&modes, &current);
    pick_list(modes, current, |choice| {
        Message::TransferSetting(TransferSetting::Checksum(choice.value))
    })
    .width(Length::Fill)
    .into()
}

fn history_limits(current: usize) -> Vec<usize> {
    let mut limits = HISTORY_LIMITS.to_vec();
    if !limits.contains(&current) {
        limits.push(current);
        limits.sort_unstable();
    }
    limits
}

fn connections(app: &Hoplix, stacked: bool) -> Element<'_, Message> {
    let strings = &app.strings;
    let settings = &app.settings;

    let attempts: Vec<Choice<u32>> = (0..=MAX_RETRY_ATTEMPTS)
        .map(|value| Choice {
            value,
            label: if value == 0 {
                strings.get("settings.retries.off").to_string()
            } else {
                value.to_string()
            },
        })
        .collect();
    let selected_attempts = selected(&attempts, &settings.retry_attempts);

    let delays: Vec<Choice<u32>> = (MIN_RETRY_DELAY..=MAX_RETRY_DELAY)
        .map(|value| Choice {
            value,
            label: strings.format("settings.seconds", &[("count", &value.to_string())]),
        })
        .collect();
    let selected_delay = selected(&delays, &settings.retry_delay);

    section(
        strings,
        Section::Connections,
        stacked,
        vec![
            setting(
                strings.get("settings.retries"),
                pick_list(attempts, selected_attempts, |choice| {
                    Message::TransferSetting(TransferSetting::RetryAttempts(choice.value))
                })
                .width(Length::Fill)
                .into(),
            ),
            setting(
                strings.get("settings.retry_delay"),
                pick_list(delays, selected_delay, |choice| {
                    Message::TransferSetting(TransferSetting::RetryDelay(choice.value))
                })
                .width(Length::Fill)
                .into(),
            ),
            checkbox_row(
                checkbox(settings.auto_reconnect)
                    .label(strings.get("settings.reconnect"))
                    .on_toggle(|value| {
                        Message::TransferSetting(TransferSetting::AutoReconnect(value))
                    })
                    .into(),
            ),
            hint(strings.get("settings.connections.hint")),
            checkbox_row(
                checkbox(settings.remember_recent)
                    .label(strings.get("settings.remember_recent"))
                    .on_toggle(Message::RememberRecent)
                    .into(),
            ),
            hint(strings.get("settings.remember_recent.hint")),
        ],
    )
}

fn passwords(app: &Hoplix, stacked: bool) -> Element<'_, Message> {
    let strings = &app.strings;
    let backends: Vec<Choice<SecretBackend>> = SecretBackend::ALL
        .into_iter()
        .map(|value| Choice {
            value,
            label: strings
                .get(match value {
                    SecretBackend::Keyring if cfg!(windows) => "settings.secrets.keyring.windows",
                    SecretBackend::Keyring => "settings.secrets.keyring",
                    SecretBackend::Vault => "settings.secrets.vault",
                })
                .to_string(),
        })
        .collect();
    let selected_backend = selected(&backends, &app.secret_backend);
    let picker = fitted(
        pick_list(backends, selected_backend, |choice| {
            Message::SecretBackendSelected(choice.value)
        })
        .width(Length::Fill),
        stacked,
    )
    .id(SECRETS_PICKER_ID);
    let secrets: Element<'_, Message> = if app.secret_backend == SecretBackend::Vault {
        let label = if app.vault.is_some() || app.vault_file_exists() {
            "settings.secrets.change"
        } else {
            "master.create"
        };
        let change = button(text(strings.get(label)))
            .style(theme::secondary_button)
            .on_press(Message::ChangeMasterPassword);
        if stacked {
            column![picker, change].spacing(8).into()
        } else {
            row![picker, change]
                .spacing(8)
                .align_y(Alignment::Center)
                .into()
        }
    } else {
        picker.into()
    };
    let mut rows = vec![
        field(strings.get("settings.secrets"), secrets),
        hint(strings.get("settings.secrets.hint")),
    ];
    if app.services.portable {
        rows.push(hint(strings.get("settings.secrets.portable")));
    }
    section(strings, Section::Passwords, stacked, rows)
}

fn editor(app: &Hoplix, stacked: bool) -> Element<'_, Message> {
    let strings = &app.strings;
    section(
        strings,
        Section::Editor,
        stacked,
        vec![
            setting(
                strings.get("settings.editor"),
                text_input(
                    strings.get("settings.editor.placeholder"),
                    &app.settings.editor,
                )
                .on_input(|editor| Message::Edit(EditMessage::EditorEdited(editor)))
                .on_submit(Message::SettingsSubmitted)
                .padding(6)
                .width(Length::Fill)
                .into(),
            ),
            checkbox_row(
                checkbox(app.settings.upload_changes_automatically)
                    .label(strings.get("settings.upload_changes"))
                    .on_toggle(|value| {
                        Message::Edit(EditMessage::UploadAutomaticallyToggled(value))
                    })
                    .into(),
            ),
            hint_text(app.text_with_shortcut("settings.editor.hint", &Action::Edit)),
        ],
    )
}

fn preview(app: &Hoplix, stacked: bool) -> Element<'_, Message> {
    let strings = &app.strings;
    let limits: Vec<Choice<u32>> = LIMIT_CHOICES
        .into_iter()
        .map(|value| Choice {
            value,
            label: if value == 0 {
                strings.get("settings.preview.ask").to_string()
            } else {
                strings.format("settings.preview.mib", &[("count", &value.to_string())])
            },
        })
        .collect();
    let current = selected(&limits, &app.settings.preview_limit);
    section(
        strings,
        Section::Preview,
        stacked,
        vec![
            setting(
                strings.get("settings.preview.limit"),
                pick_list(limits, current, |choice| {
                    Message::Preview(PreviewMessage::LimitSelected(choice.value))
                })
                .placeholder(strings.format(
                    "settings.preview.mib",
                    &[("count", &app.settings.preview_limit.to_string())],
                ))
                .width(Length::Fill)
                .into(),
            ),
            hint_text(app.text_with_shortcut("settings.preview.hint", &Action::TogglePreview)),
        ],
    )
}

fn updates(app: &Hoplix, stacked: bool) -> Element<'_, Message> {
    let strings = &app.strings;
    let checking = app.update_state == CheckState::Checking;
    let available = app.available_update();
    let status = match (&app.update_state, &available) {
        (CheckState::Checking, _) => strings.get("settings.updates.checking").to_string(),
        (CheckState::Failed(error), _) => strings.format(
            "settings.updates.failed",
            &[("detail", &shown_name(error.detail()))],
        ),
        (_, Some(update)) => strings.format(
            "settings.updates.available",
            &[("version", &update.version)],
        ),
        (CheckState::UpToDate | CheckState::Available, None) => {
            strings.get("settings.updates.up_to_date").to_string()
        }
        (CheckState::Idle, None) => String::new(),
    };
    let mut check = row![
        button(text(strings.get("settings.updates.check")))
            .style(theme::secondary_button)
            .on_press_maybe((!checking).then_some(Message::Update(UpdateMessage::CheckNow))),
        text(status),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    if let Some(update) = available {
        check = check.push(
            button(text(strings.get("update.open")))
                .style(theme::text_button)
                .on_press(Message::Update(UpdateMessage::OpenReleasePage(update.url))),
        );
    }
    let last_check = app
        .settings
        .update_last_check
        .and_then(|seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds)))
        .and_then(local_time::local)
        .map_or_else(
            || strings.get("settings.updates.never").to_string(),
            |time| local_time::format(&time, strings.get("date.format")),
        );
    section(
        strings,
        Section::Updates,
        stacked,
        vec![
            checkbox_row(
                checkbox(app.settings.update_check)
                    .label(strings.get("settings.updates.automatic"))
                    .on_toggle(|value| Message::Update(UpdateMessage::AutomaticToggled(value)))
                    .into(),
            ),
            field(
                strings.get("settings.updates.version"),
                text(CURRENT_VERSION),
            ),
            field(strings.get("settings.updates.label"), check),
            field(strings.get("settings.updates.last_check"), text(last_check)),
            hint(strings.get("settings.updates.hint")),
        ],
    )
}

// Controls

fn direction_picker<'a>(
    strings: &'a Strings,
    current: Option<usize>,
    message: fn(Option<usize>) -> TransferSetting,
) -> Element<'a, Message> {
    let mut choices = vec![Choice {
        value: None,
        label: strings.get("settings.parallel.same").to_string(),
    }];
    choices.extend((1..=MAX_PARALLEL_TRANSFERS).map(|count| Choice {
        value: Some(count),
        label: count.to_string(),
    }));
    let current = selected(&choices, &current);
    pick_list(choices, current, move |choice| {
        Message::TransferSetting(message(choice.value))
    })
    .width(Length::Fill)
    .into()
}

fn speed_limit<'a>(
    strings: &'a Strings,
    limit: SpeedLimit,
    amount: fn(String) -> TransferSetting,
    unit: fn(RateUnit) -> TransferSetting,
) -> Element<'a, Message> {
    let value = if limit.amount == 0 {
        String::new()
    } else {
        limit.amount.to_string()
    };
    let units: Vec<Choice<RateUnit>> = RateUnit::ALL
        .into_iter()
        .map(|value| Choice {
            value,
            label: strings
                .get(match value {
                    RateUnit::KiB => "settings.unit.kib",
                    RateUnit::MiB => "settings.unit.mib",
                })
                .to_string(),
        })
        .collect();
    let current = selected(&units, &limit.unit);
    row![
        text_input(strings.get("settings.limit.unlimited"), &value)
            .on_input(move |text| Message::TransferSetting(amount(text)))
            .on_submit(Message::SettingsSubmitted)
            .padding(6)
            .width(AMOUNT_WIDTH),
        pick_list(units, current, move |choice| {
            Message::TransferSetting(unit(choice.value))
        })
        .width(UNIT_WIDTH),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

// Layout

enum Row<'a> {
    Setting(&'a str, Element<'a, Message>),
    Field(&'a str, Element<'a, Message>),
    Check(Element<'a, Message>),
    Hint(&'a str),
    Text(String),
}

impl<'a> Row<'a> {
    fn view(self, stacked: bool) -> Element<'a, Message> {
        match self {
            Self::Setting(label, control) => {
                labelled(label, fitted(control, stacked).into(), stacked)
            }
            Self::Field(label, control) => labelled(label, control, stacked),
            Self::Check(control) if stacked => control,
            Self::Check(control) => row![Space::new().width(LABEL_WIDTH), control]
                .spacing(ROW_SPACING)
                .into(),
            Self::Hint(content) => text(content).size(HINT_SIZE).into(),
            Self::Text(content) => text(content).size(HINT_SIZE).into(),
        }
    }
}

fn section<'a>(
    strings: &'a Strings,
    section: Section,
    stacked: bool,
    rows: Vec<Row<'a>>,
) -> Element<'a, Message> {
    container(
        column![
            text(strings.get(section.title_key()))
                .size(18)
                .style(text::primary),
            rule::horizontal(1),
            Column::with_children(rows.into_iter().map(|row| row.view(stacked))).spacing(16),
        ]
        .spacing(12),
    )
    .id(section.id())
    .into()
}

fn labelled<'a>(
    label: &'a str,
    control: Element<'a, Message>,
    stacked: bool,
) -> Element<'a, Message> {
    if stacked {
        column![text(label), control]
            .spacing(STACKED_SPACING)
            .into()
    } else {
        row![text(label).width(LABEL_WIDTH), control]
            .spacing(ROW_SPACING)
            .align_y(Alignment::Center)
            .into()
    }
}

fn fitted<'a>(control: impl Into<Element<'a, Message>>, stacked: bool) -> Container<'a, Message> {
    let width = if stacked {
        Length::Fill
    } else {
        Length::Fixed(PICKER_WIDTH)
    };
    container(control).width(width).max_width(PICKER_WIDTH)
}

fn setting<'a>(label: &'a str, control: Element<'a, Message>) -> Row<'a> {
    Row::Setting(label, control)
}

fn field<'a>(label: &'a str, control: impl Into<Element<'a, Message>>) -> Row<'a> {
    Row::Field(label, control.into())
}

fn checkbox_row(control: Element<'_, Message>) -> Row<'_> {
    Row::Check(control)
}

fn hint(content: &str) -> Row<'_> {
    Row::Hint(content)
}

fn hint_text<'a>(content: String) -> Row<'a> {
    Row::Text(content)
}

fn selected<T: Clone + PartialEq>(choices: &[Choice<T>], value: &T) -> Option<Choice<T>> {
    choices
        .iter()
        .find(|choice| choice.value == *value)
        .cloned()
}
