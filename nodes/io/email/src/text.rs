//! What the ED reads of a mail (§7): its subject and people, then its body, with the quoted history
//! cut when the ED's memory holds it.

use crate::address::Addr;
use crate::read::Mail;

/// The most addresses a line of `To` or `Cc` names; the rest are counted, "and N more" (§7).
pub const LINE_ADDRESSES_MAX: usize = 20;

/// The words that start an attribution line and the words that end it ("On … wrote:"), in
/// English, Spanish, Portuguese, French and Italian; German's is checked apart (`is_attribution`).
const ATTRIBUTIONS: [(&str, &[&str]); 5] = [
    ("on ", &["wrote:"]),
    ("el ", &["escribió:"]),
    ("em ", &["escreveu:"]),
    ("le ", &["a écrit :", "a écrit:"]),
    ("il ", &["ha scritto:"]),
];

/// Outlook's line before the mail it quotes, in English, Spanish and Portuguese.
const OUTLOOK_MARKERS: [&str; 3] = ["original message", "mensaje original", "mensagem original"];

/// The labels of Outlook's block over the mail it quotes: `From`, `Sent` and `Subject`.
const OUTLOOK_FROM: [&str; 2] = ["from", "de"];
const OUTLOOK_SENT: [&str; 5] = ["sent", "enviado", "enviado el", "enviado em", "enviada em"];
const OUTLOOK_SUBJECT: [&str; 3] = ["subject", "asunto", "assunto"];

/// The marks a forward's subject starts with, in English, then Outlook's in Spanish, Portuguese,
/// French, German and Italian.
const FORWARD_MARKS: [&str; 7] = ["fwd", "fw", "rv", "enc", "tr", "wg", "i"];

/// What Gmail, Thunderbird and others write between dashes over the mail they forward. Gmail writes it
/// in English in every language.
const FORWARD_BETWEEN_DASHES: [&str; 7] = [
    "forwarded message",
    "mensaje reenviado",
    "mensagem encaminhada",
    "mensagem reencaminhada",
    "message transféré",
    "weitergeleitete nachricht",
    "messaggio inoltrato",
];

/// Apple Mail's line over the mail it forwards.
const FORWARD_LINES: [&str; 8] = [
    "begin forwarded message:",
    "inicio del mensaje reenviado:",
    "início da mensagem encaminhada:",
    "início da mensagem reencaminhada:",
    "début du message transféré :",
    "début du message réexpédié :",
    "anfang der weitergeleiteten nachricht:",
    "inizio messaggio inoltrato:",
];

/// Whether a mail forwards another (docs/io/io-email-threads-v1.md §3.3): its subject starts with a
/// forward's mark, or its body carries the line over a forwarded mail. Below the quoted history's
/// start that line is the history's: the mail answers one that forwarded.
pub(crate) fn is_forward(subject: Option<&str>, body: &str) -> bool {
    if subject.is_some_and(has_forward_mark) {
        return true;
    }
    let lines: Vec<&str> = body.lines().collect();
    lines
        .iter()
        .position(|line| is_forward_line(line))
        .is_some_and(|at| history_start(&lines[..at]).is_none())
}

fn has_forward_mark(subject: &str) -> bool {
    subject
        .split_once(':')
        .is_some_and(|(mark, _)| FORWARD_MARKS.contains(&normalized(mark).as_str()))
}

fn is_forward_line(line: &str) -> bool {
    between_dashes(line).is_some_and(|words| FORWARD_BETWEEN_DASHES.contains(&words.as_str()))
        || FORWARD_LINES.contains(&normalized(line).as_str())
}

/// The text an arrival carries: `Subject`, `From`, `To` and `Cc`, a blank line, then the body; the
/// quoted history cut when `cut`.
pub(crate) fn arrival_text(mail: &Mail, cut: bool) -> String {
    let mut head = Vec::new();
    if let Some(subject) = &mail.subject {
        head.push(format!("Subject: {subject}"));
    }
    head.push(format!("From: {}", mail.writer.display()));
    if !mail.to.is_empty() {
        head.push(format!("To: {}", people_line(&mail.to)));
    }
    if !mail.cc.is_empty() {
        head.push(format!("Cc: {}", people_line(&mail.cc)));
    }
    let body = if cut {
        cut_history(&mail.body)
    } else {
        mail.body.clone()
    };
    let head = head.join("\n");
    match body.trim() {
        "" => head,
        body => format!("{head}\n\n{body}"),
    }
}

fn people_line(people: &[Addr]) -> String {
    let named: Vec<String> = people
        .iter()
        .take(LINE_ADDRESSES_MAX)
        .map(Addr::display)
        .collect();
    match people.len().saturating_sub(LINE_ADDRESSES_MAX) {
        0 => named.join(", "),
        more => format!("{} and {more} more", named.join(", ")),
    }
}

/// Where the quoted history starts.
enum Start {
    /// An attribution, "On … wrote:", on `lines` lines from `at`.
    Attribution { at: usize, lines: usize },
    /// Outlook's marker or block, at `at`: all below it is the mail it quotes.
    Outlook { at: usize },
}

/// `body` without the history it quotes (§7).
///
/// - After an attribution, its `>` lines go with it, and what the person wrote above or below them
///   stays. An answer written between the quote's lines keeps it all, since the quote is what each
///   answer answers. With no `>` after it (an HTML mail made text), all from it down goes.
/// - Outlook's history, which carries no `>`, goes from its marker or block down.
/// - With neither, a block of `>` lines that ends the body goes.
///
/// A cut that leaves nothing leaves it all.
pub(crate) fn cut_history(body: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let kept: Vec<&str> = match history_start(&lines) {
        Some(Start::Attribution { at, lines: len }) => {
            let below = &lines[at + len..];
            match quoted_runs(below) {
                0 => lines[..at].to_vec(),
                1 => lines[..at]
                    .iter()
                    .chain(below.iter().filter(|line| !is_quoted(line)))
                    .copied()
                    .collect(),
                _ => return body.to_string(),
            }
        }
        Some(Start::Outlook { at }) => lines[..at].to_vec(),
        None => without_trailing_quote(&lines),
    };
    let text = tidy(&kept);
    if text.trim().is_empty() {
        body.to_string()
    } else {
        text
    }
}

fn history_start(lines: &[&str]) -> Option<Start> {
    for at in 0..lines.len() {
        if is_attribution(lines[at]) {
            return Some(Start::Attribution { at, lines: 1 });
        }
        // An attribution a mail client wrapped in two lines.
        if let Some(next) = lines.get(at + 1) {
            if starts_attribution(lines[at])
                && is_attribution(&format!("{} {}", lines[at].trim(), next.trim()))
            {
                return Some(Start::Attribution { at, lines: 2 });
            }
        }
        if is_outlook_marker(lines[at]) {
            return Some(Start::Outlook { at });
        }
        if is_outlook_block(lines, at) {
            // The line of underscores Outlook draws over its block goes with it.
            let over = (0..at)
                .rev()
                .find(|&index| !lines[index].trim().is_empty())
                .filter(|&index| is_rule(lines[index]));
            return Some(Start::Outlook {
                at: over.unwrap_or(at),
            });
        }
    }
    None
}

fn normalized(line: &str) -> String {
    line.trim()
        .replace(['\u{a0}', '\u{202f}'], " ")
        .to_lowercase()
}

fn starts_attribution(line: &str) -> bool {
    let line = normalized(line);
    ATTRIBUTIONS
        .iter()
        .any(|(start, _)| line.starts_with(start))
        || line.starts_with("am ")
}

/// "On … wrote:" and its forms in the six languages, with a digit in it (a date, an hour), so a
/// sentence of the person's own that starts and ends so is not taken for one.
fn is_attribution(line: &str) -> bool {
    let line = normalized(line);
    if !line.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    let ends = |endings: &[&str]| endings.iter().any(|ending| line.ends_with(ending));
    ATTRIBUTIONS
        .iter()
        .any(|(start, endings)| line.starts_with(start) && ends(endings))
        || (line.starts_with("am ") && line.contains(" schrieb") && line.ends_with(':'))
}

/// `-----Original Message-----` and its translations.
fn is_outlook_marker(line: &str) -> bool {
    between_dashes(line).is_some_and(|words| OUTLOOK_MARKERS.contains(&words.as_str()))
}

/// The words of a line that has them between dashes, `---- Like these ----`, in lowercase.
fn between_dashes(line: &str) -> Option<String> {
    let line = line.trim();
    (line.starts_with("--") && line.ends_with("--")).then(|| normalized(line.trim_matches('-')))
}

/// A `From:` line with a `Sent:` line and a `Subject:` line in the few that follow it.
fn is_outlook_block(lines: &[&str], at: usize) -> bool {
    if !label(lines[at]).is_some_and(|label| OUTLOOK_FROM.contains(&label.as_str())) {
        return false;
    }
    let following = &lines[at + 1..lines.len().min(at + 7)];
    let has = |labels: &[&str]| {
        following
            .iter()
            .filter_map(|line| label(line))
            .any(|label| labels.contains(&label.as_str()))
    };
    has(&OUTLOOK_SENT) && has(&OUTLOOK_SUBJECT)
}

/// A line's label, `From` of `From: …` or of `*From:* …`, in lowercase.
fn label(line: &str) -> Option<String> {
    let line = line.trim().trim_start_matches('*');
    let (label, _) = line.split_once(':')?;
    let label = normalized(label.trim_end_matches('*'));
    (!label.is_empty() && label.len() <= 12).then_some(label)
}

fn is_rule(line: &str) -> bool {
    let line = line.trim();
    line.len() >= 10 && line.chars().all(|c| c == '_')
}

fn is_quoted(line: &str) -> bool {
    line.trim_start().starts_with('>')
}

/// How many runs of `>` lines `lines` has, blank lines between them not counted.
fn quoted_runs(lines: &[&str]) -> usize {
    let mut runs = 0;
    let mut in_run = false;
    for line in lines.iter().filter(|line| !line.trim().is_empty()) {
        let quoted = is_quoted(line);
        if quoted && !in_run {
            runs += 1;
        }
        in_run = quoted;
    }
    runs
}

fn without_trailing_quote<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let mut end = lines.len();
    while end > 0 && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && (is_quoted(lines[start - 1]) || lines[start - 1].trim().is_empty()) {
        start -= 1;
    }
    if start == end {
        return lines.to_vec();
    }
    lines[..start].to_vec()
}

/// The lines joined, with no run of blank lines longer than one, and no blank end.
fn tidy(lines: &[&str]) -> String {
    let mut text = String::new();
    let mut blank = 0;
    for line in lines {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        text.push_str(line);
        text.push('\n');
    }
    text.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quoted_history_is_cut_in_each_language() {
        let attributions = [
            "On Mon, Dec 5, 2026 at 2:02 PM Juan Pérez <juan@client.example> wrote:",
            "El lun, 5 dic 2026 a las 14:02, Juan Pérez (<juan@client.example>) escribió:",
            "Em seg., 5 de dez. de 2026 às 14:02, Juan Pérez <juan@client.example> escreveu:",
            "Le lun. 5 déc. 2026 à 14:02, Juan Pérez <juan@client.example> a\u{202f}écrit :",
            "Am Mo., 5. Dez. 2026 um 14:02 Uhr schrieb Juan Pérez <juan@client.example>:",
            "Il giorno lun 5 dic 2026 alle ore 14:02 Juan Pérez <juan@client.example> ha scritto:",
        ];
        for attribution in attributions {
            let body = format!("Dale, lo veo.\n\n{attribution}\n> ¿Lo podés ver?\n> Juan\n");
            assert_eq!(cut_history(&body), "Dale, lo veo.", "{attribution}");
        }
    }

    #[test]
    fn an_attribution_wrapped_in_two_lines_is_cut() {
        let body = "Perfecto.\n\nOn Mon, Dec 5, 2026 at 2:02 PM Juan Pérez <\njuan@client.example> wrote:\n\n> ¿Lo podés ver?\n";
        assert_eq!(cut_history(body), "Perfecto.");
    }

    #[test]
    fn outlooks_history_is_cut_by_its_marker_and_by_its_block() {
        let marker = "Listo.\n\n-----Original Message-----\nFrom: Juan\nSent: Monday\nTo: Laura\nSubject: Informe\n\n¿Lo podés ver?";
        assert_eq!(cut_history(marker), "Listo.");
        let block = "Listo.\n\n________________________________\nDe: Juan Pérez <juan@client.example>\nEnviado el: lunes, 5 de diciembre de 2026 14:02\nPara: Laura <laura@lab.test>\nAsunto: Informe\n\n¿Lo podés ver?";
        assert_eq!(cut_history(block), "Listo.");
        let portuguese = "Ok.\n\n*De:* Juan\n*Enviada em:* segunda-feira\n*Para:* Laura\n*Assunto:* Informe\n\nPode ver?";
        assert_eq!(cut_history(portuguese), "Ok.");
    }

    #[test]
    fn what_the_person_wrote_below_the_quote_stays() {
        let body = "Hola,\n\nOn Mon, Dec 5, 2026 at 2:02 PM Juan <juan@client.example> wrote:\n> ¿Lo podés ver?\n\nSí, mañana.\n";
        assert_eq!(cut_history(body), "Hola,\n\nSí, mañana.");
    }

    #[test]
    fn answers_between_the_quotes_lines_keep_it_all() {
        let body = "On Mon, Dec 5, 2026 at 2:02 PM Juan <juan@client.example> wrote:\n> ¿Punto 1?\nSí.\n> ¿Punto 2?\nNo.\n";
        assert_eq!(cut_history(body), body);
    }

    #[test]
    fn a_cut_that_leaves_nothing_leaves_it_all() {
        let body =
            "On Mon, Dec 5, 2026 at 2:02 PM Juan <juan@client.example> wrote:\n> ¿Lo podés ver?\n";
        assert_eq!(cut_history(body), body);
    }

    #[test]
    fn a_sentence_of_the_persons_own_is_not_an_attribution() {
        let body = "On the other hand, my boss wrote:\nwe go ahead.\n";
        assert_eq!(cut_history(body), body.trim_end());
    }

    #[test]
    fn a_quote_that_ends_the_body_with_no_attribution_is_cut() {
        let body = "Dale.\n\n> ¿Lo podés ver?\n> Juan\n";
        assert_eq!(cut_history(body), "Dale.");
    }

    #[test]
    fn a_forward_is_told_by_its_subject_or_by_the_line_over_what_it_forwards() {
        for subject in [
            "Fwd: Informe",
            "FW: Informe",
            "RV: RE: Informe",
            "TR : Rapport",
        ] {
            assert!(is_forward(Some(subject), "Para vos."), "{subject}");
        }
        for subject in ["Re: Fwd: Informe", "Informe", "Trámite: alta"] {
            assert!(!is_forward(Some(subject), "Para vos."), "{subject}");
        }
        // Gmail's, measured 2026-12-11; Thunderbird's and Apple Mail's.
        for line in [
            "---------- Forwarded message ---------",
            "-------- Mensaje reenviado --------",
            "Begin forwarded message:",
            "Début du message transféré\u{a0}:",
        ] {
            let body = format!("Para vos.\n\n{line}\nFrom: Laura\nSubject: Informe\n\nHola.\n");
            assert!(is_forward(Some("Informe"), &body), "{line}");
        }
        // An answer whose quoted history holds a forward forwards nothing.
        let answer = "Dale.\n\nEl lun, 5 dic 2026 a las 14:02, Juan (<juan@client.example>) \
                      escribió:\n\n---------- Forwarded message ---------\nFrom: Ana\n";
        assert!(!is_forward(Some("Re: Informe"), answer));
    }

    #[test]
    fn a_line_of_people_past_20_counts_the_rest() {
        let people: Vec<Addr> = (1..=23)
            .map(|n| Addr::new(&format!("p{n}@x.example"), None))
            .collect();
        let line = people_line(&people);
        assert!(line.ends_with("p20@x.example and 3 more"), "{line}");
        assert!(!line.contains("p21@"), "{line}");
    }
}
