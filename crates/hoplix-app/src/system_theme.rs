use iced::theme::Mode;
use iced::{Subscription, Task};

// Reading

#[cfg(not(target_os = "linux"))]
pub fn current() -> Task<Mode> {
    iced::system::theme()
}

// The subscription reports the current mode first, so no change between reading and
// subscribing gets lost.
#[cfg(target_os = "linux")]
pub fn current() -> Task<Mode> {
    Task::none()
}

#[cfg(not(target_os = "linux"))]
pub fn changes() -> Subscription<Mode> {
    iced::system::theme_changes()
}

// iced reads the mode on Linux through mundy, which still depends on zbus 5. Asking the desktop
// portal directly keeps zbus 6 the only D-Bus library.
#[cfg(target_os = "linux")]
pub fn changes() -> Subscription<Mode> {
    Subscription::run(portal::color_scheme)
}

// Desktop portal

#[cfg(target_os = "linux")]
mod portal {
    use iced::futures::channel::mpsc;
    use iced::futures::{SinkExt, Stream, StreamExt};
    use iced::theme::Mode;
    use zbus::proxy::CacheProperties;
    use zbus::{Connection, OwnedVariant, Variant};

    const APPEARANCE: &str = "org.freedesktop.appearance";
    const COLOR_SCHEME: &str = "color-scheme";
    const PREFER_DARK: u32 = 1;
    const PREFER_LIGHT: u32 = 2;

    #[zbus::proxy(
        interface = "org.freedesktop.portal.Settings",
        default_service = "org.freedesktop.portal.Desktop",
        default_path = "/org/freedesktop/portal/desktop"
    )]
    trait Settings {
        // ReadOne replaces Read, but xdg-desktop-portal only has it since 1.17, while Debian 12
        // ships 1.16 and Ubuntu 22.04 1.14. Read wraps the value in one more variant.
        fn read(&self, namespace: &str, key: &str) -> zbus::Result<OwnedVariant>;

        #[zbus(signal)]
        fn setting_changed(
            &self,
            namespace: &str,
            key: &str,
            value: Variant<'_>,
        ) -> zbus::Result<()>;
    }

    pub fn color_scheme() -> impl Stream<Item = Mode> {
        iced::stream::channel(1, async |mut output| {
            // Without a desktop portal there is no system preference to follow.
            let _ = report_color_scheme(&mut output).await;
        })
    }

    async fn report_color_scheme(output: &mut mpsc::Sender<Mode>) -> zbus::Result<()> {
        let connection = Connection::session().await?;
        let settings = SettingsProxy::builder(&connection)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let mut changes = settings
            .receive_setting_changed_with_args(&[(0, APPEARANCE), (1, COLOR_SCHEME)])
            .await?;
        let current = settings
            .read(APPEARANCE, COLOR_SCHEME)
            .await
            .map_or(Mode::None, |value| mode(value.into()));
        if output.send(current).await.is_err() {
            return Ok(());
        }
        while let Some(change) = changes.next().await {
            let Ok(arguments) = change.args() else {
                continue;
            };
            if output.send(mode(arguments.value)).await.is_err() {
                break;
            }
        }
        Ok(())
    }

    pub(super) fn mode(value: Variant<'_>) -> Mode {
        match value.downcast::<u32>() {
            Ok(PREFER_DARK) => Mode::Dark,
            Ok(PREFER_LIGHT) => Mode::Light,
            _ => Mode::None,
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use iced::theme::Mode;
    use zbus::Variant;

    use super::portal::mode;

    #[test]
    fn reads_the_portal_color_scheme() {
        assert_eq!(mode(Variant::from(1_u32)), Mode::Dark);
        assert_eq!(mode(Variant::from(2_u32)), Mode::Light);
        assert_eq!(mode(Variant::from(0_u32)), Mode::None);
    }

    #[test]
    fn unwraps_the_variant_that_read_adds() {
        let nested = Variant::Variant(Box::new(Variant::from(1_u32)));
        assert_eq!(mode(nested), Mode::Dark);
    }

    #[test]
    fn treats_unknown_values_as_no_preference() {
        assert_eq!(mode(Variant::from(3_u32)), Mode::None);
        assert_eq!(mode(Variant::from(1_i32)), Mode::None);
        assert_eq!(mode(Variant::from("prefer-dark")), Mode::None);
    }
}
