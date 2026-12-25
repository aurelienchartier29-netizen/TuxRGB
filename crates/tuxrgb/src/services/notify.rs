//! Desktop notifications, and the clicks on them.

use super::ServiceEvent;
#[cfg(target_os = "linux")]
use std::sync::Arc;
use tokio::sync::mpsc;

/// Windows: notifications as balloons of the tray icon (shown
/// as toasts by Windows 10/11); a click opens TuxRGB.
#[cfg(windows)]
#[derive(Clone)]
pub(super) struct Notifier;

#[cfg(windows)]
impl Notifier {
    pub async fn new(_ev: mpsc::UnboundedSender<ServiceEvent>) -> Option<Self> {
        Some(Self)
    }

    pub async fn send(&self, summary: &str, body: &str, _action: Option<(String, String)>) {
        crate::tray::notify(summary, body);
    }
}

/// freedesktop notifications: sends them and reports clicks.
#[cfg(target_os = "linux")]
#[derive(Clone)]
pub(super) struct Notifier {
    proxy: zbus::Proxy<'static>,
    ids: Arc<std::sync::Mutex<Vec<u32>>>,
}

#[cfg(target_os = "linux")]
impl Notifier {
    pub async fn new(ev: mpsc::UnboundedSender<ServiceEvent>) -> Option<Self> {
        use futures::StreamExt;
        let conn = zbus::Connection::session().await.ok()?;
        let proxy = zbus::Proxy::new(
            &conn,
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
        )
        .await
        .ok()?;
        let ids = Arc::new(std::sync::Mutex::new(Vec::new()));
        if let Ok(mut clicks) = proxy.receive_signal("ActionInvoked").await {
            let ids = ids.clone();
            tokio::spawn(async move {
                while let Some(m) = clicks.next().await {
                    if let Ok((id, action)) = m.body().deserialize::<(u32, String)>()
                        && ids.lock().is_ok_and(|v| v.contains(&id))
                    {
                        let key = action.strip_prefix("fix:").map(str::to_owned);
                        let _ = ev.send(ServiceEvent::NotificationClicked(key));
                    }
                }
            });
        }
        Some(Self { proxy, ids })
    }

    pub async fn send(&self, summary: &str, body: &str, action: Option<(String, String)>) {
        use std::collections::HashMap;
        use zbus::zvariant::Value;
        let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
        hints.insert("desktop-entry", Value::from(crate::paths::APP_ID));
        hints.insert("urgency", Value::from(1u8));
        let open = crate::i18n::t("Ouvrir TuxRGB");
        let fix = action.map(|(key, label)| (format!("fix:{key}"), label));
        let mut actions = vec!["default", open, "open", open];
        if let Some((key, label)) = &fix {
            actions.push(key);
            actions.push(label);
        }
        let r = self
            .proxy
            .call::<_, _, u32>(
                "Notify",
                &(
                    "TuxRGB",
                    0u32,
                    crate::paths::APP_ID,
                    summary,
                    body,
                    actions,
                    hints,
                    -1i32,
                ),
            )
            .await;
        match r {
            Ok(id) => {
                if let Ok(mut v) = self.ids.lock() {
                    v.push(id);
                }
            }
            Err(e) => tracing::info!("desktop notification not shown: {e}"),
        }
    }
}
