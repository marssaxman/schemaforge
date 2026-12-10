use std::ops::Range;

pub fn format_spanned_error(
    kind: &str,
    source: &str,
    message: &str,
    span: &Range<usize>,
) -> String {
    let len = source.len();
    let start = span.start.min(len);
    let end = span.end.min(len).max(start);

    let (line_no, line_start) = line_start_for_offset(source, start);
    let line_end = source[line_start..]
        .find('\n')
        .map(|rel| line_start + rel)
        .unwrap_or(len);
    let line_text = &source[line_start..line_end];

    let col = start.saturating_sub(line_start) + 1;
    let caret_col = start.saturating_sub(line_start);

    let mut caret_width = if end > start { end - start } else { 1 };
    if start < line_end {
        caret_width = caret_width.min(line_end - start).max(1);
    } else {
        caret_width = 1;
    }

    format!(
        "{kind} at {line_no}:{col}: {message}\n{line_no:>4} | {line_text}\n     | {spaces}{carets}",
        spaces = " ".repeat(caret_col),
        carets = "^".repeat(caret_width),
    )
}

fn line_start_for_offset(source: &str, offset: usize) -> (usize, usize) {
    let mut line_no = 1;
    let mut line_start = 0;

    for (idx, b) in source.bytes().enumerate() {
        if idx >= offset {
            break;
        }
        if b == b'\n' {
            line_no += 1;
            line_start = idx + 1;
        }
    }

    (line_no, line_start)
}
