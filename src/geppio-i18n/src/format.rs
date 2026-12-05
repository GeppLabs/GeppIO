//! Positional placeholders.

/// `template` with each `{n}` replaced by `args[n]`.
///
/// One pass from left to right: an argument that itself contains `{1}` stays literal, and a
/// `{` that does not open a placeholder with an argument (`{x}`, `{9}` with fewer
/// arguments, no closing `}`) is kept as written.
pub fn fill(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open + 1..];
        let close = tail.find('}');
        let index = close.and_then(|c| tail[..c].parse::<usize>().ok());
        match (close, index.and_then(|i| args.get(i))) {
            (Some(c), Some(arg)) => {
                out.push_str(arg);
                rest = &tail[c + 1..];
            }
            _ => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}
