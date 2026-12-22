//! Grade and findings extraction from generated review outputs.
//!
//! Reviews follow the prompts in `guidance`. Each review ends with a grade and
//! a findings entry. The grade is one letter from S to F.
//! Findings are `none` when no gaps remain, otherwise a list.
//! Markdown emphasis around labels is ignored. Missing or unrecognized entries
//! become `Unknown`.

/// Whether a review output reports findings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Findings {
    /// The review explicitly reports no findings.
    None,
    /// The review lists findings after the `Findings:` label.
    Some,
    /// The review has no recognizable findings entry.
    Unknown,
}

impl Findings {
    /// Returns the findings label shown in `meta_review.md`.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Findings::None => "none",
            Findings::Some => "present",
            Findings::Unknown => "unknown",
        }
    }
}

/// Parsed grade and findings state for one review output.
pub(crate) struct Summary {
    /// Recognized grade letter from S to F.
    pub(crate) grade: Option<char>,
    /// Whether the review reports findings.
    pub(crate) findings: Findings,
}

impl Summary {
    /// Returns a summary for a missing or unparseable review output.
    pub(crate) fn unknown() -> Self {
        Summary {
            grade: None,
            findings: Findings::Unknown,
        }
    }

    /// Returns the grade label shown in `meta_review.md`.
    pub(crate) fn grade_label(&self) -> String {
        match self.grade {
            Some(grade) => grade.to_string(),
            None => "unknown".to_string(),
        }
    }
}

/// Parses one review output into its grade and findings state.
pub(crate) fn parse_review(text: &str) -> Summary {
    Summary {
        grade: parse_grade(text),
        findings: parse_findings(text),
    }
}

/// Removes Markdown emphasis characters used around labels and values.
fn strip_markup(line: &str) -> String {
    line.chars()
        .filter(|&ch| ch != '*' && ch != '_' && ch != '`')
        .collect()
}

/// Returns the last recognized `Grade:` letter in `text`.
fn parse_grade(text: &str) -> Option<char> {
    let mut grade = None;
    for line in text.lines() {
        let cleaned = strip_markup(line);
        let Some(index) = cleaned.to_ascii_lowercase().find("grade:") else {
            continue;
        };
        let rest = cleaned[index + "grade:".len()..].trim_start();
        let Some(ch) = rest.chars().next() else {
            continue;
        };
        let upper = ch.to_ascii_uppercase();
        if matches!(upper, 'S' | 'A' | 'B' | 'C' | 'D' | 'E' | 'F') {
            grade = Some(upper);
        }
    }
    grade
}

/// Finds the `Findings:` entry and classifies the text that follows it.
fn parse_findings(text: &str) -> Findings {
    let lines: Vec<&str> = text.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        let cleaned = strip_markup(line);
        let trimmed = strip_number_prefix(cleaned.trim());
        let Some(rest) = strip_findings_label(trimmed) else {
            continue;
        };
        let mut body = String::from(rest.trim());
        for following in &lines[index + 1..] {
            body.push('\n');
            body.push_str(&strip_markup(following));
        }
        return classify_findings(&body);
    }
    Findings::Unknown
}

/// Removes a leading list number such as `3.` or `3)`.
fn strip_number_prefix(line: &str) -> &str {
    let digits = line.chars().take_while(|ch| ch.is_ascii_digit()).count();
    if digits == 0 {
        return line;
    }
    let rest = line[digits..].trim_start();
    if let Some(after) = rest.strip_prefix('.') {
        return after.trim_start();
    }
    if let Some(after) = rest.strip_prefix(')') {
        return after.trim_start();
    }
    line
}

/// Returns the text after a leading `Findings` label and optional colon.
fn strip_findings_label(line: &str) -> Option<&str> {
    let (label, tail) = line.split_at_checked("findings".len())?;
    if !label.eq_ignore_ascii_case("findings") {
        return None;
    }
    let tail = tail.trim_start();
    let tail = tail.strip_prefix(':').unwrap_or(tail);
    Some(tail.trim_start())
}

/// Classifies the body following a `Findings` label as none or present.
fn classify_findings(body: &str) -> Findings {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Findings::Unknown;
    }
    let lower = trimmed.to_ascii_lowercase();
    let head = lower.trim_start_matches(['-', ' ', '\n']);
    if head.starts_with("none") || head.starts_with("no findings") {
        Findings::None
    } else {
        Findings::Some
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_function_style_review() {
        let text = "1. **Explanation:** does work\n\n2. **Grade: B**\n\n\
                    3. **Findings: none**\n";
        let summary = parse_review(text);
        assert_eq!(summary.grade, Some('B'));
        assert_eq!(summary.findings, Findings::None);
    }

    #[test]
    fn parses_findings_list_without_colon() {
        let text = "1. Explanation\n\n2. Grade: B\n\n3. **Findings**\n\
                    - contract unclear\n- doc wrong\n";
        let summary = parse_review(text);
        assert_eq!(summary.grade, Some('B'));
        assert_eq!(summary.findings, Findings::Some);
    }

    #[test]
    fn parses_module_style_review() {
        let text = "1. What is clear\n\n2. What is not clear\n\n\
                    3. Grade: S\n\n4. Findings: none\n";
        let summary = parse_review(text);
        assert_eq!(summary.grade, Some('S'));
        assert_eq!(summary.findings, Findings::None);
    }

    #[test]
    fn missing_fields_become_unknown() {
        let summary = parse_review("1. What is clear\n");
        assert_eq!(summary.grade, None);
        assert_eq!(summary.findings, Findings::Unknown);
    }
}
