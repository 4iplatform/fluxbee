//! The quoted history and the signature cut from a mail's text (docs/digital-executive-v1-stage-4.md
//! §3.2), so the agent reads what the sender wrote now; the history is already in its thread.
//!
//! - **Quoted lines:** every line that starts with `>`.
//! - **An attribution** ("On … wrote:" and its forms in Spanish, Portuguese, French, German and
//!   Italian, over up to three lines) that a quoted line follows.
//! - **Outlook's header block** ("-----Original Message-----", or `From:` followed by `Sent:`, in
//!   the same six languages): it and everything below it, since Outlook quotes without `>`.
//! - **A signature:** from a line that is exactly `-- ` to the end.
//!
//! A forward keeps its whole text: what it carries is what its sender wants read. A cut that would
//! leave nothing leaves the whole text, which is harmless.

/// The prefixes of a forward's subject: its text is never cut.
const FORWARD_PREFIXES: &[&str] = &["fwd", "fw", "rv", "tr", "wg", "enc", "i"];

/// What starts a line of Outlook's header block: `From:` in each language.
const OUTLOOK_FROM: &[&str] = &["from", "de", "von", "da"];

/// What follows it within the block: `Sent:` in each language (Outlook's Spanish says "Enviado
/// el:").
const OUTLOOK_SENT: &[&str] = &[
    "sent",
    "enviado",
    "enviado el",
    "enviada",
    "envoyé",
    "gesendet",
    "inviato",
];

/// The words of Outlook's separator line ("-----Original Message-----") in each language.
const ORIGINAL_MESSAGE: &[&str] = &[
    "original message",
    "mensaje original",
    "mensagem original",
    "message d'origine",
    "ursprüngliche nachricht",
    "messaggio originale",
];

/// Whether `subject` is a forward's: `Fwd:`, `Fw:` and their translations, before any `Re:`.
pub fn is_forward(subject: &str) -> bool {
    let first = subject
        .trim_start()
        .split(':')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    subject.contains(':') && FORWARD_PREFIXES.contains(&first.as_str())
}

/// `text` without its quoted history and its signature; the whole `text` (trimmed) when the cut
/// would leave nothing or `subject` is a forward's.
pub fn cut_history(text: &str, subject: &str) -> String {
    let whole = text.trim_end().trim_start_matches('\n').to_string();
    if is_forward(subject) {
        return whole;
    }
    let lines: Vec<&str> = text.lines().collect();

    // Outlook's block, and everything below it.
    let end = outlook_block_start(&lines).unwrap_or(lines.len());
    let mut kept: Vec<&str> = Vec::with_capacity(end);
    let mut index = 0;
    while index < end {
        if let Some(span) = attribution_span(&lines[..end], index) {
            index += span;
            continue;
        }
        let line = lines[index];
        if !is_quoted(line) {
            kept.push(line);
        }
        index += 1;
    }

    // The signature, from its `-- ` line.
    if let Some(at) = kept.iter().position(|line| *line == "-- ") {
        kept.truncate(at);
    }

    let cut = tidy(kept);
    if cut.trim().is_empty() {
        whole
    } else {
        cut
    }
}

fn is_quoted(line: &str) -> bool {
    line.trim_start().starts_with('>')
}

/// Lines trimmed at their ends, runs of blank lines as one, none at the start or the end.
fn tidy(lines: Vec<&str>) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in lines {
        let line = line.trim_end();
        if line.is_empty() && out.last().is_none_or(|last| last.is_empty()) {
            continue;
        }
        out.push(line);
    }
    while out.last().is_some_and(|last| last.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// The number of lines (1 to 3) of an attribution that starts at `index`, when a quoted line
/// follows it (blank lines between them allowed).
fn attribution_span(lines: &[&str], index: usize) -> Option<usize> {
    let first = lines[index].trim();
    if !starts_an_attribution(first) {
        return None;
    }
    let mut joined = String::new();
    for span in 1..=3 {
        let line = lines.get(index + span - 1)?.trim();
        if span > 1 && (line.is_empty() || is_quoted(line)) {
            return None;
        }
        if !joined.is_empty() {
            joined.push(' ');
        }
        joined.push_str(line);
        if joined.chars().count() > 400 {
            return None;
        }
        if ends_an_attribution(&joined) {
            let next = lines[index + span..]
                .iter()
                .find(|line| !line.trim().is_empty())?;
            return is_quoted(next).then_some(span);
        }
    }
    None
}

/// The first word of an attribution: "On" (English), "El" (Spanish), "Em" (Portuguese), "Le"
/// (French), "Am" (German), "Il" (Italian).
fn starts_an_attribution(line: &str) -> bool {
    ["On ", "El ", "Em ", "Le ", "Am ", "Il "]
        .iter()
        .any(|word| line.starts_with(word))
}

fn ends_an_attribution(joined: &str) -> bool {
    let lower = joined.to_lowercase();
    let lower = lower.trim_end();
    if lower.starts_with("on ") {
        return lower.ends_with("wrote:");
    }
    if lower.starts_with("el ") {
        return lower.ends_with("escribió:") || lower.ends_with("escribio:");
    }
    if lower.starts_with("em ") {
        return lower.ends_with("escreveu:");
    }
    if lower.starts_with("le ") {
        return lower.ends_with("a écrit :")
            || lower.ends_with("a écrit:")
            || lower.ends_with("a ecrit :")
            || lower.ends_with("a ecrit:");
    }
    if lower.starts_with("am ") {
        return lower.contains(" schrieb ") && lower.ends_with(':');
    }
    if lower.starts_with("il ") {
        return lower.ends_with("ha scritto:");
    }
    false
}

/// Where Outlook's header block starts: its separator line ("-----Original Message-----", or the
/// rule of underscores or dashes right above a `From:`), or a `From:` line that a `Sent:` line
/// follows within the next three non-blank lines.
fn outlook_block_start(lines: &[&str]) -> Option<usize> {
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if is_original_message_separator(trimmed) {
            return Some(index);
        }
        if header_field(trimmed, OUTLOOK_FROM) {
            let sent_follows = lines[index + 1..]
                .iter()
                .map(|line| line.trim())
                .filter(|line| !line.is_empty())
                .take(3)
                .any(|line| header_field(line, OUTLOOK_SENT));
            if sent_follows {
                let above = lines[..index]
                    .iter()
                    .rposition(|line| !line.trim().is_empty());
                return Some(match above {
                    Some(above) if is_rule(lines[above].trim()) => above,
                    _ => index,
                });
            }
        }
    }
    None
}

fn is_original_message_separator(line: &str) -> bool {
    if !(line.starts_with("---") && line.ends_with("---")) {
        return false;
    }
    let words = line.trim_matches('-').trim().to_lowercase();
    ORIGINAL_MESSAGE.contains(&words.as_str())
}

/// A rule: Outlook's line of underscores, or the dashes an HTML `<hr>` became.
fn is_rule(line: &str) -> bool {
    (line.len() >= 10 && line.chars().all(|ch| ch == '_'))
        || (line.len() >= 3 && line.chars().all(|ch| ch == '-'))
}

/// Whether `line` is a header field named one of `names` (`From:`, `De :`, `**From:**`), with a
/// value.
fn header_field(line: &str, names: &[&str]) -> bool {
    let line = line.trim_start_matches('*');
    let Some((name, value)) = line.split_once(':') else {
        return false;
    };
    let name = name.trim().trim_end_matches('*').trim().to_lowercase();
    names.contains(&name.as_str()) && !value.trim().trim_start_matches('*').trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_lines_and_an_english_attribution_are_cut() {
        let text = "Yes, attached.\n\nOn Sat, Nov 28, 2026 at 2:02 PM Juan Pérez <\n\
                    juan@client.example> wrote:\n\n> Can you send the report?\n> Thanks\n";
        assert_eq!(cut_history(text, "Re: Report"), "Yes, attached.");
    }

    #[test]
    fn the_attributions_of_six_languages_are_cut() {
        for attribution in [
            "On 28/11/2026 14:02, Juan Pérez wrote:",
            "El sáb, 28 nov 2026 a las 14:02, Juan Pérez (<juan@client.example>) escribió:",
            "Em sáb., 28 de nov. de 2026 às 14:02, Juan Pérez <juan@client.example> escreveu:",
            "Le sam. 28 nov. 2026 à 14:02, Juan Pérez <juan@client.example> a écrit :",
            "Am Sa., 28. Nov. 2026 um 14:02 Uhr schrieb Juan Pérez <juan@client.example>:",
            "Il giorno sab 28 nov 2026 alle ore 14:02 Juan Pérez <juan@client.example> ha scritto:",
        ] {
            let text = format!("Done.\n\n{attribution}\n> The question\n> > older\n");
            assert_eq!(cut_history(&text, "Re: x"), "Done.", "{attribution}");
        }
    }

    #[test]
    fn an_interleaved_reply_keeps_its_answers() {
        let text =
            "On Sat, Nov 28, 2026, Juan wrote:\n> Can you send the report?\nYes, attached.\n\
                    > And the invoice?\nNext week.\n";
        assert_eq!(cut_history(text, "Re: x"), "Yes, attached.\nNext week.");
    }

    #[test]
    fn outlooks_header_block_and_what_follows_are_cut() {
        let english = "Thanks, received.\n\n________________________________\nFrom: Juan Pérez \
                       <juan@client.example>\nSent: Saturday, November 28, 2026 2:02 PM\nTo: \
                       Laura <laura@acme.example>\nSubject: Report\n\nHere is the report.\n";
        assert_eq!(cut_history(english, "RE: Report"), "Thanks, received.");

        let original = "Thanks.\n\n-----Original Message-----\nFrom: juan@client.example\n\
                        Sent: Saturday\n\nolder text\n";
        assert_eq!(cut_history(original, "RE: Report"), "Thanks.");

        for (from, sent) in [
            (
                "De: Juan",
                "Enviado el: sábado, 28 de noviembre de 2026 14:02",
            ),
            ("De : Juan", "Envoyé : samedi 28 novembre 2026 14:02"),
            ("Von: Juan", "Gesendet: Samstag, 28. November 2026 14:02"),
            ("Da: Juan", "Inviato: sabato 28 novembre 2026 14:02"),
        ] {
            let text = format!("Thanks.\n\n{from}\n{sent}\nPara: Laura\n\nolder\n");
            assert_eq!(cut_history(&text, "RE: x"), "Thanks.", "{from}");
        }
        let portuguese = "Thanks.\n\nDe: Juan\nEnviado: sábado\nPara: Laura\n\nolder\n";
        assert_eq!(cut_history(portuguese, "RES: x"), "Thanks.");
        // A From: line with no Sent: below it is a line like any other.
        let text = "From: the warehouse, all is fine.\nBye\n";
        assert_eq!(
            cut_history(text, "x"),
            "From: the warehouse, all is fine.\nBye"
        );
    }

    #[test]
    fn outlooks_html_reply_is_cut_once_turned_into_text() {
        use crate::html::html_to_text;
        let html = "<div><p class=MsoNormal>Thanks, received.<o:p></o:p></p><div \
                    style=\"border-top:solid #E1E1E1 1.0pt\"><p class=MsoNormal><b>From:</b> \
                    Juan &lt;juan@client.example&gt;<br><b>Sent:</b> Saturday, November 28, 2026 \
                    2:02 PM<br><b>To:</b> Laura<br><b>Subject:</b> Report</p></div>\
                    <p>Here is the report.</p></div>";
        assert_eq!(
            cut_history(&html_to_text(html), "RE: Report"),
            "Thanks, received."
        );
        let with_rule = "<p>Thanks.</p><hr><p><b>From:</b> Juan<br><b>Sent:</b> Sat</p><p>old</p>";
        assert_eq!(cut_history(&html_to_text(with_rule), "RE: x"), "Thanks.");
    }

    #[test]
    fn a_signature_is_cut_from_its_dashes() {
        let text = "See you Monday.\n\n-- \nJuan Pérez\nClient S.A.\n";
        assert_eq!(cut_history(text, "Meeting"), "See you Monday.");
        // Two dashes without the space are no signature line.
        let text = "One\n--\nTwo\n";
        assert_eq!(cut_history(text, "x"), "One\n--\nTwo");
    }

    #[test]
    fn a_cut_that_leaves_nothing_leaves_the_whole_text() {
        let text = "> only a quote\n> nothing else\n";
        assert_eq!(cut_history(text, "Re: x"), "> only a quote\n> nothing else");
        let text = "-- \nJust a signature\n";
        assert_eq!(cut_history(text, "x"), "-- \nJust a signature");
    }

    #[test]
    fn a_forward_keeps_its_whole_text() {
        let text = "Laura, see below.\n\n-- \nJuan\n\n---------- Forwarded message ---------\n\
                    From: Ana <ana@client.example>\nDate: Fri\n\n> quoted in the forward\n";
        assert_eq!(cut_history(text, "Fwd: Prices"), text.trim_end());
        assert!(is_forward("FW: x") && is_forward("RV: x") && !is_forward("Re: Fwd: x"));
    }

    #[test]
    fn a_sentence_that_looks_like_an_attribution_stays_without_a_quote_below() {
        let text = "On Monday the team wrote:\nthe plan is ready.\n";
        assert_eq!(
            cut_history(text, "x"),
            "On Monday the team wrote:\nthe plan is ready."
        );
    }
}
