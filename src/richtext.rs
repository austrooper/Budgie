//! Plain-text layout ("- " and "1. " lists, blank-line paragraphs) to HTML for rich paste.

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#x27;")
}

fn bullet(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let mut c = t.chars();
    let first = c.next()?;
    if !matches!(first, '-' | '*' | '•') {
        return None;
    }
    let rest = c.as_str();
    let body = rest.trim_start();
    (body.len() < rest.len() && !body.is_empty()).then_some(body)
}

fn number(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let rest = &t[digits..];
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
    let body = rest.trim_start();
    (body.len() < rest.len() && !body.is_empty()).then_some(body)
}

pub fn to_html(text: &str) -> String {
    let mut out = String::new();
    let mut para: Vec<String> = Vec::new();
    let mut list: Option<&str> = None;
    let flush = |para: &mut Vec<String>, out: &mut String| {
        if !para.is_empty() {
            out.push_str(&format!("<p>{}</p>", para.join("<br>")));
            para.clear();
        }
    };
    let close = |list: &mut Option<&str>, out: &mut String| {
        if let Some(tag) = list.take() {
            out.push_str(&format!("</{tag}>"));
        }
    };
    for line in text.lines() {
        let item = bullet(line).map(|b| ("ul", b)).or_else(|| number(line).map(|n| ("ol", n)));
        if let Some((tag, body)) = item {
            flush(&mut para, &mut out);
            if list != Some(tag) {
                close(&mut list, &mut out);
                out.push_str(&format!("<{tag}>"));
                list = Some(tag);
            }
            out.push_str(&format!("<li>{}</li>", escape(body)));
        } else if line.trim().is_empty() {
            flush(&mut para, &mut out);
            close(&mut list, &mut out);
        } else {
            close(&mut list, &mut out);
            para.push(escape(line.trim()));
        }
    }
    flush(&mut para, &mut out);
    close(&mut list, &mut out);
    out
}

pub fn is_multiline(text: &str) -> bool {
    text.trim().contains('\n')
}
