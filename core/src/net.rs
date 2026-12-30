//! Secure connections to services. Every one is checked against the certificates the system trusts,
//! which system updates keep current and to which the owner can add their own.
use std::time::Duration;

/// Redirects are not followed: they could carry an access key to another site.
pub fn agent(connect_s: u64, total_s: u64) -> ureq::Agent {
    builder(connect_s).timeout(Duration::from_secs(total_s)).build()
}
/// For answers that arrive bit by bit: only silence ends the connection.
pub fn stream(connect_s: u64, silence_s: u64) -> ureq::Agent {
    builder(connect_s).timeout_read(Duration::from_secs(silence_s)).build()
}
fn builder(connect_s: u64) -> ureq::AgentBuilder {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(connect_s)).redirects(0)
}
/// Why a connection was not safe, in plain words. None when something else went wrong.
pub fn unsafe_link(e: &ureq::Error) -> Option<String> {
    let ureq::Error::Transport(_) = e else { return None };
    explain(&e.to_string())
}
/// Understands the wording of both the service's own connections and the browser.
pub fn explain(t: &str) -> Option<String> {
    let has = |l: &[&str]| l.iter().any(|w| t.contains(w));
    let what = if has(&["NotValidYet", "not valid yet"]) {
        "its certificate is not valid yet"
    } else if has(&["Expired", "certificate expired", "ERR_CERT_DATE_INVALID"]) {
        "its certificate has expired"
    } else if has(&["NotValidForName", "not valid for name", "ERR_CERT_COMMON_NAME_INVALID"]) {
        "its certificate belongs to another address"
    } else if has(&["UnknownIssuer", "ERR_CERT_AUTHORITY_INVALID", "SelfSigned", "CaUsedAsEndEntity"]) {
        "nobody this device trusts has vouched for its certificate"
    } else if has(&["Revoked", "ERR_CERT_REVOKED"]) {
        "its certificate was withdrawn"
    } else if has(&["invalid peer certificate", "ERR_CERT_", "ERR_SSL_", "received fatal alert", "InvalidCertificate"]) {
        "its secure connection is faulty"
    } else {
        return None;
    };
    // A device without its own clock battery can wake up with a wrong date, and then no certificate fits.
    let clock = if what.contains("valid yet") || what.contains("expired") {
        format!(" This device believes it is {}. If that is wrong, correct the clock first.", crate::util::run(&["date", "+%-d %B %Y"], 3).unwrap_or_default())
    } else {
        String::new()
    };
    Some(format!("The connection was stopped, because {what}. Nothing was sent.{clock}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn certificate_trouble_is_named_and_other_trouble_is_not() {
        for (t, w) in [("invalid peer certificate: Expired", "expired"), ("invalid peer certificate: certificate not valid for name \"a\"", "another address"), ("invalid peer certificate: UnknownIssuer", "trusts"),
            ("net::ERR_CERT_DATE_INVALID", "expired"), ("net::ERR_CERT_AUTHORITY_INVALID", "trusts"), ("net::ERR_SSL_PROTOCOL_ERROR", "faulty")] {
            assert!(explain(t).is_some_and(|x| x.contains(w)), "{t}");
        }
        for t in ["Connection refused", "Dns Failed", "net::ERR_NAME_NOT_RESOLVED", "timed out"] {
            assert!(explain(t).is_none(), "{t}");
        }
    }
}
