//! Clients for other system services: polkit and power-profiles-daemon.

use std::collections::HashMap;

use amdcp_core::model::{POLKIT_ACTION, PpdStatus};
use zbus::message::Header;
use zbus::{Connection, OwnedVariant, Variant, proxy};

#[proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
trait Authority {
    #[allow(clippy::type_complexity)]
    fn check_authorization(
        &self,
        subject: &(&str, HashMap<&str, Variant<'_>>),
        action_id: &str,
        details: &HashMap<&str, &str>,
        flags: u32,
        cancellation_id: &str,
    ) -> zbus::Result<(bool, bool, HashMap<String, String>)>;
}

const ALLOW_USER_INTERACTION: u32 = 1;

/// Asks polkit whether the sender of `header` may change hardware settings.
/// Polkit shows the password prompt in the caller's session if needed.
pub async fn authorize(conn: &Connection, header: &Header<'_>) -> zbus::fdo::Result<()> {
    let sender = header
        .sender()
        .ok_or_else(|| zbus::fdo::Error::AccessDenied("message has no sender".into()))?;
    let authority = AuthorityProxy::new(conn).await?;
    let subject = ("system-bus-name", HashMap::from([("name", Variant::from(sender.as_str()))]));
    let (authorized, _challenge, _) = authority
        .check_authorization(&subject, POLKIT_ACTION, &HashMap::new(), ALLOW_USER_INTERACTION, "")
        .await
        .map_err(|e| zbus::fdo::Error::AccessDenied(format!("polkit: {e}")))?;
    if authorized {
        Ok(())
    } else {
        Err(zbus::fdo::Error::AccessDenied("not authorized to change hardware settings".into()))
    }
}

#[proxy(
    interface = "org.freedesktop.UPower.PowerProfiles",
    default_service = "org.freedesktop.UPower.PowerProfiles",
    default_path = "/org/freedesktop/UPower/PowerProfiles"
)]
pub trait PowerProfiles {
    #[zbus(property)]
    fn active_profile(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn set_active_profile(&self, profile: &str) -> zbus::Result<()>;
    #[zbus(property)]
    fn profiles(&self) -> zbus::Result<Vec<HashMap<String, OwnedVariant>>>;
    #[zbus(property)]
    fn performance_degraded(&self) -> zbus::Result<String>;
}

/// Connects to power-profiles-daemon, trying the current bus name first and
/// the pre-0.20 `net.hadess` name second.
pub async fn ppd(conn: &Connection) -> Option<PowerProfilesProxy<'static>> {
    if let Ok(p) = PowerProfilesProxy::new(conn).await
        && p.active_profile().await.is_ok()
    {
        return Some(p);
    }
    let legacy = PowerProfilesProxy::builder(conn)
        .destination("net.hadess.PowerProfiles")
        .path("/net/hadess/PowerProfiles")
        .interface("net.hadess.PowerProfiles")
        .build()
        .await
        .ok()?;
    legacy.active_profile().await.is_ok().then_some(legacy)
}

pub async fn ppd_status(p: &PowerProfilesProxy<'_>) -> Option<PpdStatus> {
    let active_profile = p.active_profile().await.ok()?;
    let profiles = p
        .profiles()
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(|m| m.get("Profile")?.downcast_ref::<&str>().ok().map(str::to_owned))
        .collect();
    let degraded = p.performance_degraded().await.ok().filter(|s| !s.is_empty());
    Some(PpdStatus { active_profile, profiles, degraded })
}
