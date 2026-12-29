//! A message's text, in and out (docs/io/io-slack-v1.md §9, part 3). In: Slack writes a person, a
//! channel and a link as codes between `<` and `>`, and escapes three signs; the ED reads words, and
//! no Slack id. Out: the ED's text goes as Markdown, and one longer than Slack takes goes in parts.

/// What one message's `markdown_text` holds at most. Slack says 12,000 characters; the node counts
/// bytes, which is never more characters.
pub const PART_MAX_BYTES: usize = 12_000;

/// The word for someone a text names whose name Slack did not give.
const SOMEONE: &str = "someone";

/// The Slack users a text names (`<@U…>` with no name beside it), each once, for their names to be
/// asked before the text is read.
pub fn named_users(text: &str) -> Vec<String> {
    let mut users: Vec<String> = Vec::new();
    for code in codes(text) {
        let (target, label) = split(code);
        if let (Some(user), None) = (target.strip_prefix('@'), label) {
            if !user.is_empty() && !users.iter().any(|known| known == user) {
                users.push(user.to_string());
            }
        }
    }
    users
}

/// The text as a person reads it: each of Slack's codes as words, and its three escaped signs as
/// themselves. `name_of` gives the name of a user the text names.
pub fn words(text: &str, name_of: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find(['>', '<', '\n']) {
            Some(end) if after[end..].starts_with('>') => {
                match word(&after[..end], name_of) {
                    Some(word) => out.push_str(&word),
                    None => out.push_str(&rest[start..start + end + 2]),
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// What stands between `<` and `>`, for each code of a text.
fn codes(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        match after.find(['>', '<', '\n']) {
            Some(end) if after[end..].starts_with('>') => {
                found.push(&after[..end]);
                rest = &after[end + 1..];
            }
            _ => rest = after,
        }
    }
    found
}

/// A code's target and the label Slack wrote beside it, when it wrote one.
fn split(code: &str) -> (&str, Option<&str>) {
    match code.split_once('|') {
        Some((target, label)) => (
            target.trim(),
            Some(label.trim()).filter(|label| !label.is_empty()),
        ),
        None => (code.trim(), None),
    }
}

/// A code as words. None for what is no code of Slack's: it stays as it was written.
fn word(code: &str, name_of: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let (target, label) = split(code);
    if let Some(user) = target.strip_prefix('@') {
        let name = label
            .map(|label| label.trim_start_matches('@').to_string())
            .or_else(|| name_of(user))
            .unwrap_or_else(|| SOMEONE.to_string());
        return Some(format!("@{name}"));
    }
    if target.starts_with('#') {
        return Some(match label {
            Some(label) => format!("#{}", label.trim_start_matches('#')),
            None => "#a-channel".to_string(),
        });
    }
    if let Some(special) = target.strip_prefix('!') {
        if let Some(label) = label {
            return Some(label.to_string());
        }
        return Some(match special.split('^').next().unwrap_or_default() {
            call @ ("here" | "channel" | "everyone") => format!("@{call}"),
            "subteam" => "@a-group".to_string(),
            _ => String::new(),
        });
    }
    let address = ["mailto:", "tel:"]
        .iter()
        .find_map(|scheme| target.strip_prefix(scheme));
    if address.is_none() && !target.contains("://") {
        return None;
    }
    let address = address.unwrap_or(target);
    Some(match label {
        Some(label) if label != address && label != target => format!("{label} ({address})"),
        _ => address.to_string(),
    })
}

/// A text for Slack, in parts of at most `max` bytes each, cut where a paragraph ends when one ends
/// in a part's last three quarters, else at a line's end, else at a space.
pub fn parts(text: &str, max: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = text.trim();
    while rest.len() > max {
        let mut limit = max;
        while !rest.is_char_boundary(limit) {
            limit -= 1;
        }
        let window = &rest[..limit];
        let least = limit / 4;
        let cut = ["\n\n", "\n", " "]
            .iter()
            .find_map(|end| window.rfind(*end).filter(|at| *at >= least))
            .unwrap_or(limit);
        // A cut at zero would never end: a `max` smaller than a character takes that character.
        let cut = match cut {
            0 => rest.chars().next().map_or(rest.len(), char::len_utf8),
            cut => cut,
        };
        let (part, after) = rest.split_at(cut);
        if !part.trim().is_empty() {
            parts.push(part.trim_end().to_string());
        }
        rest = after.trim_start();
    }
    if !rest.is_empty() {
        parts.push(rest.to_string());
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        words(text, &|user| {
            (user == "U1").then(|| "Ana López".to_string())
        })
    }

    #[test]
    fn slacks_codes_become_words_and_no_id_stays() {
        assert_eq!(
            read("hola <@U1>, hablé con <@U2|pedro> y <@U3>"),
            "hola @Ana López, hablé con @pedro y @someone"
        );
        assert_eq!(
            read("mirá <#C123|ventas> y <#C999>"),
            "mirá #ventas y #a-channel"
        );
        assert_eq!(
            read("<!here> <!channel> <!everyone> <!subteam^S1|@soporte> <!subteam^S2>"),
            "@here @channel @everyone @soporte @a-group"
        );
        assert_eq!(
            read("el <!date^1700000000^{date}|14 de noviembre>"),
            "el 14 de noviembre"
        );
    }

    #[test]
    fn a_link_keeps_its_address_and_its_label() {
        assert_eq!(
            read("ver <https://acme.example/p?a=1&amp;b=2|el pedido> y <https://acme.example>"),
            "ver el pedido (https://acme.example/p?a=1&b=2) y https://acme.example"
        );
        assert_eq!(
            read("a <mailto:ana@lab.test|ana@lab.test> o <tel:+5411|+54 11>"),
            "a ana@lab.test o +54 11 (+5411)"
        );
    }

    #[test]
    fn what_a_person_typed_stays_as_typed() {
        assert_eq!(read("1 &lt; 2 &amp;&amp; 3 &gt; 2"), "1 < 2 && 3 > 2");
        assert_eq!(read("a < b y <sin cerrar"), "a < b y <sin cerrar");
        assert_eq!(read("<no es un código>"), "<no es un código>");
        assert_eq!(read("dos\n<líneas\n>"), "dos\n<líneas\n>");
        assert_eq!(read("<<@U1>>"), "<@Ana López>");
        assert_eq!(read(""), "");
    }

    #[test]
    fn the_users_a_text_names_are_asked_once_each() {
        assert_eq!(
            named_users("<@U1> y <@U2|pedro>, <@U3>, otra vez <@U1> y <#C1|ventas>"),
            vec!["U1".to_string(), "U3".to_string()]
        );
        assert!(named_users("nadie").is_empty());
    }

    #[test]
    fn a_short_text_is_one_part() {
        assert_eq!(parts("  hola\n\nmundo  ", 100), vec!["hola\n\nmundo"]);
        assert!(parts("   ", 100).is_empty());
    }

    #[test]
    fn a_long_text_is_cut_where_a_paragraph_ends() {
        let text = format!(
            "{}\n\n{}\n\n{}",
            "a".repeat(40),
            "b".repeat(40),
            "c".repeat(40)
        );
        let cut = parts(&text, 100);
        assert_eq!(
            cut,
            vec![
                format!("{}\n\n{}", "a".repeat(40), "b".repeat(40)),
                "c".repeat(40)
            ]
        );
        assert!(cut.iter().all(|part| part.len() <= 100));
    }

    #[test]
    fn with_no_paragraph_it_is_cut_at_a_line_then_at_a_space_then_anywhere() {
        let lines = format!("{}\n{}", "a".repeat(60), "b".repeat(60));
        assert_eq!(parts(&lines, 100), vec!["a".repeat(60), "b".repeat(60)]);
        let spaced = format!("{} {}", "a".repeat(60), "b".repeat(60));
        assert_eq!(parts(&spaced, 100), vec!["a".repeat(60), "b".repeat(60)]);
        let solid = "a".repeat(250);
        let cut = parts(&solid, 100);
        assert_eq!(
            cut.iter().map(String::len).collect::<Vec<_>>(),
            vec![100, 100, 50]
        );
        assert_eq!(cut.concat(), solid);
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        let text = "ñ".repeat(120);
        let cut = parts(&text, 101);
        assert!(cut.iter().all(|part| part.len() <= 101));
        assert_eq!(cut.concat(), text);
    }
}
