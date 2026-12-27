#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accent;
mod app;
mod appearance;
mod batch_rename;
mod commands;
mod compare;
mod connect_form;
mod context_menu;
mod copy_path;
mod edits;
mod file_drop;
mod file_list;
mod folder_chooser;
mod format;
mod i18n;
mod icon;
mod key_tools;
mod local_time;
mod opener;
mod preview;
mod prompts;
mod properties;
mod queue_store;
mod recent_actions;
mod route_form;
mod search;
mod secret_text;
mod session;
mod settings;
mod settings_navigation;
mod shortcut_editor;
mod shortcuts;
mod site_actions;
mod site_exchange;
mod site_form;
mod system_theme;
mod theme;
mod title_bar;
mod transfer_settings;
mod transfers;
mod ui;
mod updates;
mod watch;

#[cfg(test)]
mod ui_tests;

use app::Hoplix;
use session::{MIN_WINDOW_SIZE, Session};

// Constants

const WINDOW_ICON_SIZE: u8 = 64;
#[cfg(target_os = "linux")]
const APPLICATION_ID: &str = "hoplix";

// Entry point

fn main() -> iced::Result {
    restrict_dll_search();
    let window = hoplix_core::config_dir()
        .map(|directory| Session::load(&directory))
        .and_then(|session| session.window)
        .unwrap_or_default();
    let position = window
        .usable_position()
        .map_or(iced::window::Position::Default, |(x, y)| {
            iced::window::Position::Specific(iced::Point::new(x, y))
        });
    iced::application(Hoplix::new, Hoplix::update, Hoplix::view)
        .title(Hoplix::title)
        .theme(Hoplix::theme)
        .subscription(Hoplix::subscription)
        .window(iced::window::Settings {
            size: iced::Size::new(window.width, window.height),
            position,
            maximized: window.maximized,
            min_size: Some(MIN_WINDOW_SIZE),
            icon: icon::window_icon(WINDOW_ICON_SIZE),
            exit_on_close_request: false,
            platform_specific: platform_window_settings(),
            ..iced::window::Settings::default()
        })
        .run()
}

#[cfg(target_os = "linux")]
fn platform_window_settings() -> iced::window::settings::PlatformSpecific {
    iced::window::settings::PlatformSpecific {
        application_id: APPLICATION_ID.to_string(),
        ..Default::default()
    }
}

#[cfg(not(target_os = "linux"))]
fn platform_window_settings() -> iced::window::settings::PlatformSpecific {
    iced::window::settings::PlatformSpecific::default()
}

// Platform

#[cfg(windows)]
#[allow(unsafe_code)]
fn restrict_dll_search() {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    // wgpu loads the Direct3D, DXGI and Vulkan libraries by name at runtime; without this
    // they would also be looked up next to the exe and in the working directory. Static
    // imports are covered by /DEPENDENTLOADFLAG in build/resources.rs.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

#[cfg(not(windows))]
fn restrict_dll_search() {}
