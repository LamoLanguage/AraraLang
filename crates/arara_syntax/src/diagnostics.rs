use ariadne::{Color, Label, Report, ReportKind, Source};

use crate::span::Span;

pub fn render_diagnostic(
    filename: &str,
    source: &str,
    span: Span,
    message: &str,
    label: &str,
) -> String {
    let mut buf = Vec::new();
    let range = clamp_span(source, span);
    let _ = Report::build(ReportKind::Error, (filename, range.clone()))
        .with_message(message)
        .with_label(
            Label::new((filename, range))
                .with_message(label)
                .with_color(Color::Red),
        )
        .finish()
        .write((filename, Source::from(source)), &mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

fn clamp_span(source: &str, span: Span) -> std::ops::Range<usize> {
    let len = source.len();
    let start = span.start.min(len);
    let end = span.end.min(len).max(start);
    if start == end && len > 0 && start == len {
        (len - 1)..len
    } else {
        start..end
    }
}
