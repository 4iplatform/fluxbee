//! Whether a call of the channel's shared door is Slack's (docs/io/io-slack-v1.md §12.14, point
//! 2). Slack signs each call with the app's signing secret: HMAC-SHA256 over
//! `v0:<timestamp>:<body>`, said as `v0=<hex>` in `x-slack-signature`, with the timestamp in
//! `x-slack-request-timestamp`. Every node of the channel gets every call of the door, so a call
//! another workspace's app signed, or nobody did, fails here and is dropped without a word. The
//! check is over the exact bytes that came, and in constant time.

use std::collections::BTreeMap;

use ring::hmac;

/// The two headers of a call the contract's door declares: SY.edge hands in no other.
pub const SIGNATURE: &str = "x-slack-signature";
pub const TIMESTAMP: &str = "x-slack-request-timestamp";
/// The version of Slack's signing, the only one there is.
const VERSION: &str = "v0";
/// A signature's bytes: SHA-256's.
const SIGNATURE_BYTES: usize = 32;
/// How far from the hive's clock a call's timestamp may be: Slack's own five minutes.
const AGE_MAX_S: u64 = 5 * 60;

/// Why a call is not taken as Slack's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Not {
    /// A header is missing, or it is not of its form.
    Unsigned,
    /// Its timestamp is more than five minutes from the hive's clock: a call kept and sent again.
    Old,
    /// Its signature is not the one the app's signing secret gives.
    Forged,
}

/// Whether `value` may be an app's signing secret. A token given in its place is said so, by its
/// kind and never by its value.
pub fn secret_shape(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err(
            "the credential holds no signing_secret: give the Signing Secret of the workspace's \
             app, from its Basic Information page"
                .to_string(),
        );
    }
    if value.starts_with("xox") || value.starts_with("xapp-") {
        return Err(
            "the signing_secret is a token: it takes the Signing Secret of the workspace's app, \
             from its Basic Information page, with which the node tells Slack's calls from any \
             other"
                .to_string(),
        );
    }
    Ok(())
}

/// Whether the call with these headers and this body is Slack's, signed with `secret`, at `now_s`
/// (seconds since the epoch, by the hive's clock).
pub fn check(
    secret: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
    now_s: u64,
) -> Result<(), Not> {
    let (Some(signature), Some(timestamp)) = (headers.get(SIGNATURE), headers.get(TIMESTAMP))
    else {
        return Err(Not::Unsigned);
    };
    // Digits alone: what Slack signed is the header's text, so nothing else stands for a number.
    let timestamp = timestamp.trim();
    if timestamp.is_empty() || !timestamp.bytes().all(|digit| digit.is_ascii_digit()) {
        return Err(Not::Unsigned);
    }
    let at: u64 = timestamp.parse().map_err(|_| Not::Unsigned)?;
    let given = signature
        .trim()
        .strip_prefix(VERSION)
        .and_then(|rest| rest.strip_prefix('='))
        .and_then(unhex)
        .ok_or(Not::Unsigned)?;
    if now_s.abs_diff(at) > AGE_MAX_S {
        return Err(Not::Old);
    }
    let mut signed = Vec::with_capacity(VERSION.len() + timestamp.len() + body.len() + 2);
    signed.extend_from_slice(VERSION.as_bytes());
    signed.push(b':');
    signed.extend_from_slice(timestamp.as_bytes());
    signed.push(b':');
    signed.extend_from_slice(body);
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    hmac::verify(&key, &signed, &given).map_err(|_| Not::Forged)
}

/// A signature's bytes from its hex, when it is one.
fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if text.len() != SIGNATURE_BYTES * 2 {
        return None;
    }
    text.chunks_exact(2)
        .map(|pair| {
            let high = char::from(pair[0]).to_digit(16)?;
            let low = char::from(pair[1]).to_digit(16)?;
            u8::try_from((high << 4) | low).ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of Slack's own documentation ("Verifying requests from Slack"): its signing
    /// secret, its timestamp, its body and the signature they give. Public, and of no app.
    const SECRET: &str = "8f742231b10e8888abcd99yyyzzz85a5";
    const AT: u64 = 1_531_420_618;
    const BODY: &str = "token=xyzz0WbapA4vBCDEFasx0q6G&team_id=T1DC2JH3J&team_domain=testteamnow\
        &channel_id=G8PSS9T3V&channel_name=foobar&user_id=U2CERLKJA&user_name=roadrunner\
        &command=%2Fwebhook-collect&text=&response_url=https%3A%2F%2Fhooks.slack.com%2Fcommands\
        %2FT1DC2JH3J%2F397700885554%2F96rGlfmibIGlgcZRskXaIFfN\
        &trigger_id=398738663015.47445629121.803a0bc887a14d10d2c447fce8b6703c";
    const SIGNED: &str = "v0=a2114d57b48eac39b9ad189dd8316235a7b4a8d21a10bd27519666489c69b503";

    fn headers(signature: &str, timestamp: &str) -> BTreeMap<String, String> {
        BTreeMap::from([
            (SIGNATURE.to_string(), signature.to_string()),
            (TIMESTAMP.to_string(), timestamp.to_string()),
        ])
    }

    fn slacks() -> BTreeMap<String, String> {
        headers(SIGNED, &AT.to_string())
    }

    #[test]
    fn slacks_documented_example_passes() {
        assert_eq!(check(SECRET, &slacks(), BODY.as_bytes(), AT), Ok(()));
        // The hex's case says nothing: its bytes are what is compared.
        let upper = format!("v0={}", SIGNED[3..].to_uppercase());
        assert_eq!(
            check(
                SECRET,
                &headers(&upper, &AT.to_string()),
                BODY.as_bytes(),
                AT
            ),
            Ok(())
        );
    }

    #[test]
    fn a_call_is_taken_within_five_minutes_of_the_hives_clock_either_way() {
        let body = BODY.as_bytes();
        assert_eq!(check(SECRET, &slacks(), body, AT + 300), Ok(()));
        assert_eq!(check(SECRET, &slacks(), body, AT - 300), Ok(()));
        // A call kept and sent again later, however well signed.
        assert_eq!(check(SECRET, &slacks(), body, AT + 301), Err(Not::Old));
        assert_eq!(check(SECRET, &slacks(), body, AT - 301), Err(Not::Old));
    }

    #[test]
    fn the_signature_is_over_the_exact_bytes_with_the_apps_own_secret() {
        // Another app's secret: another workspace's call, which every node of the channel gets.
        let other = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            check(other, &slacks(), BODY.as_bytes(), AT),
            Err(Not::Forged)
        );
        // One byte more, or one changed: not what Slack signed.
        let longer = format!("{BODY}\n");
        assert_eq!(
            check(SECRET, &slacks(), longer.as_bytes(), AT),
            Err(Not::Forged)
        );
        let changed = BODY.replace("roadrunner", "roadrunneR");
        assert_eq!(
            check(SECRET, &slacks(), changed.as_bytes(), AT),
            Err(Not::Forged)
        );
        // Another moment's signature does not sign this one.
        let moved = headers(SIGNED, &(AT + 1).to_string());
        assert_eq!(check(SECRET, &moved, BODY.as_bytes(), AT), Err(Not::Forged));
    }

    #[test]
    fn a_json_body_is_checked_as_it_came() {
        // Made-up values: an event's body, signed with a made-up secret.
        let secret = "0123456789abcdef0123456789abcdef";
        let body = r#"{"type":"event_callback","event":{"type":"message","channel_type":"im","channel":"D1","user":"U2","text":"hola","ts":"1767225600.000100"}}"#;
        let signed = headers(
            "v0=5e261cc5860789a4781fe2a6ec5850d9d4cd2ee3e2d63755eba195b1429bf724",
            "1767225600",
        );
        assert_eq!(
            check(secret, &signed, body.as_bytes(), 1_767_225_660),
            Ok(())
        );
        // The same JSON written another way is other bytes.
        let spaced = body.replace("\":\"", "\": \"");
        assert_eq!(
            check(secret, &signed, spaced.as_bytes(), 1_767_225_660),
            Err(Not::Forged)
        );
    }

    #[test]
    fn a_call_with_no_signature_of_its_form_is_unsigned() {
        let body = BODY.as_bytes();
        let at = AT.to_string();
        let mut none = slacks();
        none.remove(SIGNATURE);
        assert_eq!(check(SECRET, &none, body, AT), Err(Not::Unsigned));
        let mut none = slacks();
        none.remove(TIMESTAMP);
        assert_eq!(check(SECRET, &none, body, AT), Err(Not::Unsigned));
        for signature in [
            "",
            "v0=",
            "v0=a2114d57",
            "v1=a2114d57b48eac39b9ad189dd8316235a7b4a8d21a10bd27519666489c69b503",
            "a2114d57b48eac39b9ad189dd8316235a7b4a8d21a10bd27519666489c69b503",
            "v0=z2114d57b48eac39b9ad189dd8316235a7b4a8d21a10bd27519666489c69b503",
        ] {
            assert_eq!(
                check(SECRET, &headers(signature, &at), body, AT),
                Err(Not::Unsigned),
                "{signature}"
            );
        }
        for timestamp in ["", "soon", "-1531420618", "1531420618.5", "+1531420618"] {
            assert_eq!(
                check(SECRET, &headers(SIGNED, timestamp), body, AT),
                Err(Not::Unsigned),
                "{timestamp}"
            );
        }
    }

    #[test]
    fn a_token_given_as_the_signing_secret_is_said_so() {
        assert_eq!(secret_shape("0123456789abcdef0123456789abcdef"), Ok(()));
        let none = secret_shape("").expect_err("none");
        assert!(none.contains("holds no signing_secret"), "{none}");
        for token in ["xoxp-1-2-3-abc", "xoxb-1-2-abc", "xapp-1-A-2-abc"] {
            let why = secret_shape(token).expect_err("a token");
            assert!(why.contains("is a token"), "{why}");
            assert!(!why.contains("abc"), "a secret is never said: {why}");
        }
    }
}
