//! Who a request counts for when many people share one public address (a venue, a campus, a
//! mobile carrier behind NAT).
//!
//! An address alone cannot tell ten players apart, so an address-scoped rule counts each
//! caller in a bucket of their own: the account when signed in, otherwise the address together
//! with the device id the browser keeps. Those personal buckets only throttle: a device id is
//! chosen by the client, and an account is not banned for a busy tab. The address as a whole is
//! still counted, at `SHARED_FACTOR` times the rule's limit, and only that shared bucket can ban
//! the address, so a crowd behind one NAT is not banned for being a crowd while a script that
//! rotates device ids still meets a ceiling. A caller with neither account nor device id is
//! judged by the rule as written, on the address.

use crate::rule::{Rule, Scope};

/// How many times a rule's limit the whole address may use before it is throttled or banned.
pub const SHARED_FACTOR: u32 = 10;

/// The shortest and longest device id accepted.
const DEVICE_LEN: std::ops::RangeInclusive<usize> = 16..=64;

/// Who sent a request, as far as the server can tell.
#[derive(Debug, Clone, Copy)]
pub struct Client<'a> {
    pub ip: &'a str,
    /// The address cannot be told apart from others (no peer address known).
    pub ip_unknown: bool,
    pub user_id: Option<i64>,
    pub device: Option<&'a str>,
}

/// A device id as the browser sends it: letters, digits, `-` and `_`, 16 to 64 characters.
/// Anything else is ignored, so it cannot carry text into logs or keys.
pub fn device_id(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|d| {
        DEVICE_LEN.contains(&d.len())
            && d.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

/// The buckets one request is counted in for `rule`: each is the rule to apply (limits and
/// ban settings) and the subject string. Checked in order; the first that denies decides.
pub fn buckets(rule: &Rule, client: Client<'_>) -> Vec<(Rule, String)> {
    match rule.scope {
        Scope::User => client
            .user_id
            .map(|id| vec![(rule.clone(), id.to_string())])
            .unwrap_or_default(),
        Scope::Ip => {
            let personal = match (client.user_id, client.device) {
                (Some(id), _) => Some(format!("user:{id}")),
                (None, Some(device)) => Some(format!("device:{}|{device}", client.ip)),
                (None, None) => None,
            };
            let never_ban = |r: &Rule| Rule {
                strikes_to_ban: None,
                ..r.clone()
            };
            let Some(personal) = personal else {
                // An address we cannot tell apart from every other caller is never banned.
                let shared = if client.ip_unknown {
                    never_ban(rule)
                } else {
                    rule.clone()
                };
                return vec![(shared, client.ip.to_owned())];
            };
            let mut ceiling = Rule {
                max_requests: rule.max_requests.saturating_mul(SHARED_FACTOR),
                ..rule.clone()
            };
            if client.ip_unknown {
                ceiling = never_ban(&ceiling);
            }
            vec![
                (never_ban(rule), personal),
                (ceiling, format!("shared:{}", client.ip)),
            ]
        }
    }
}

/// The subject an address ban is written for, from a bucket subject: only the shared address
/// bucket and the plain address can ban.
pub fn banned_address(subject: &str) -> &str {
    subject.strip_prefix("shared:").unwrap_or(subject)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Decision;
    use crate::Limiter;

    fn login_rule() -> Rule {
        Rule {
            id: 1,
            endpoint: "POST /api/v1/auth/player-login".into(),
            max_requests: 3,
            window_secs: 60,
            scope: Scope::Ip,
            strikes_to_ban: Some(2),
            ban_secs: 900,
        }
    }

    fn run(limiter: &mut Limiter, rule: &Rule, client: Client<'_>, now: i64) -> Decision {
        for (r, subject) in buckets(rule, client) {
            let d = limiter.check(&r, &subject, now);
            if d != Decision::Allow {
                return d;
            }
        }
        Decision::Allow
    }

    fn device(n: usize) -> String {
        format!("device-{n:0>12}")
    }

    #[test]
    fn ten_people_behind_one_address_each_get_their_own_budget() {
        let rule = login_rule();
        let mut limiter = Limiter::new();
        let ids: Vec<String> = (0..10).map(device).collect();
        // Each of the ten uses their whole personal budget: nobody is refused or banned.
        for id in &ids {
            for _ in 0..3 {
                let client = Client {
                    ip: "203.0.113.7",
                    ip_unknown: false,
                    user_id: None,
                    device: Some(id),
                };
                assert_eq!(run(&mut limiter, &rule, client, 100), Decision::Allow);
            }
        }
        // One of them going on is throttled alone, never banned.
        let noisy = Client {
            ip: "203.0.113.7",
            ip_unknown: false,
            user_id: None,
            device: Some(&ids[0]),
        };
        for _ in 0..10 {
            assert!(matches!(
                run(&mut limiter, &rule, noisy, 101),
                Decision::Throttle { .. }
            ));
        }
        let other = Client {
            device: Some(&ids[1]),
            ..noisy
        };
        // A neighbour signs in on a fresh window and is not held up by the noisy one.
        assert_eq!(run(&mut limiter, &rule, other, 161), Decision::Allow);
    }

    #[test]
    fn rotating_device_ids_still_meets_the_shared_ceiling_and_its_ban() {
        let rule = login_rule();
        let mut limiter = Limiter::new();
        let mut decisions = Vec::new();
        for n in 0..40 {
            let id = device(n);
            let client = Client {
                ip: "198.51.100.9",
                ip_unknown: false,
                user_id: None,
                device: Some(&id),
            };
            decisions.push(run(&mut limiter, &rule, client, 100));
        }
        // The ban itself is enforced from the ban list; the limiter starts over after it.
        let first_ban = decisions
            .iter()
            .position(|d| matches!(d, Decision::Ban { .. }))
            .expect("the shared address is banned");
        let allowed = decisions[..first_ban]
            .iter()
            .filter(|d| **d == Decision::Allow)
            .count();
        assert_eq!(
            allowed, 30,
            "the address as a whole gets ten times the limit"
        );
    }

    #[test]
    fn signed_in_callers_count_per_account_and_unknown_callers_as_before() {
        let rule = login_rule();
        let b = buckets(
            &rule,
            Client {
                ip: "203.0.113.7",
                ip_unknown: false,
                user_id: Some(42),
                device: Some("device-000000000001"),
            },
        );
        assert_eq!(b[0].1, "user:42");
        assert_eq!(
            b[0].0.strikes_to_ban, None,
            "an account is throttled, not banned"
        );
        assert_eq!(b[1].1, "shared:203.0.113.7");
        assert_eq!(b[1].0.max_requests, 30);
        let plain = buckets(
            &rule,
            Client {
                ip: "203.0.113.7",
                ip_unknown: false,
                user_id: None,
                device: None,
            },
        );
        assert_eq!(plain, vec![(rule.clone(), "203.0.113.7".to_owned())]);
        let unknown = buckets(
            &rule,
            Client {
                ip: "0.0.0.0",
                ip_unknown: true,
                user_id: None,
                device: None,
            },
        );
        assert_eq!(unknown[0].0.strikes_to_ban, None);
        assert_eq!(banned_address("shared:203.0.113.7"), "203.0.113.7");
    }

    #[test]
    fn device_ids_are_plain_tokens() {
        assert_eq!(
            device_id(Some("abcdefABCDEF0123-_")),
            Some("abcdefABCDEF0123-_")
        );
        assert_eq!(device_id(Some("short")), None);
        assert_eq!(device_id(Some("has space in it 0123456")), None);
        assert_eq!(device_id(Some("line\nbreak0123456789")), None);
        assert_eq!(device_id(Some(&"x".repeat(65))), None);
        assert_eq!(device_id(None), None);
    }
}
