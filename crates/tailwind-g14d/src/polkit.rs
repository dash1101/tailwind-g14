//! Authorize D-Bus callers through polkit (action `io.github.dash1101.tailwind-g14.manage`; the active
//! local user is allowed without a password, see the .policy file).

use std::collections::HashMap;
use zbus::{fdo, message::Header, zvariant::Value, Connection};

#[zbus::proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
trait Authority {
    fn check_authorization(
        &self,
        subject: &(&str, HashMap<&str, Value<'_>>),
        action_id: &str,
        details: HashMap<&str, &str>,
        flags: u32,
        cancellation_id: &str,
    ) -> zbus::Result<(bool, bool, HashMap<String, String>)>;
}

const ALLOW_USER_INTERACTION: u32 = 1;

pub async fn authorize(conn: &Connection, header: &Header<'_>) -> fdo::Result<()> {
    authorize_action(conn, header, tailwind_ipc::POLKIT_ACTION).await
}

pub async fn authorize_action(conn: &Connection, header: &Header<'_>, action: &str) -> fdo::Result<()> {
    let sender = header.sender().ok_or_else(|| fdo::Error::AccessDenied("caller has no bus name".into()))?;
    let proxy = AuthorityProxy::new(conn).await.map_err(|e| fdo::Error::Failed(format!("polkit: {e}")))?;
    let subject = ("system-bus-name", HashMap::from([("name", Value::from(sender.as_str()))]));
    let (ok, _, _) = proxy
        .check_authorization(&subject, action, HashMap::new(), ALLOW_USER_INTERACTION, "")
        .await
        .map_err(|e| fdo::Error::Failed(format!("polkit: {e}")))?;
    if ok {
        Ok(())
    } else {
        Err(fdo::Error::AccessDenied("not authorized".into()))
    }
}
