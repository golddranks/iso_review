//! Review prompts embedded into generated Markdown inputs.
//!
//! Function and module inputs carry their own review criteria so an isolated
//! reviewer needs no external instructions. The meta-review prompt tells a
//! meta-reviewer how to verify those reviews against inputs and source files.
//! `render::render_meta_review_input` combines `META_REVIEW_PREAMBLE`,
//! `FUNCTION_REVIEW_GUIDANCE`, `MODULE_REVIEW_GUIDANCE`,
//! and `META_REVIEW_OUTPUT`.

/// Review instructions included at the top of every module-doc input.
pub(crate) const MODULE_REVIEW_GUIDANCE: &str = "\
## Review guidance

You are reviewing one Rust module's documentation and organization.
Use only this file: the target module's docs, its recursive parent docs
from the crate root down, and the docs and signatures of items declared
in the module. Item bodies are excluded.
The Review guidance section is instructions, not module documentation.
Ask what is clear and what is not clear or confusing.
Focus on genuine comprehension blockers: missing purpose, missing or
misorganized contents, unclear item grouping or naming, or unclear role
in the crate.
Comment on module organization visible in the item list and signatures,
including grouping, naming, visibility, and public surface.
Respect the module context: visibility differences inside a private or
binary-internal module are not findings unless they contradict
documented intent.
Do not report test scaffolding or unshown runtime, threading, or
 dependency details unless they are needed to understand the module's
 role.
If no comprehension gap remains, write `Findings: none`.

Respond in this format:
1. What is clear.
2. What is not clear or confusing.
3. Grade: S, A, B, C, D, E, or F.
4. Findings: only genuine comprehension gaps, or `none`.

Grades:
- S: perfectly clear from the allowed evidence;
  no comprehension blockers.
- A: clear and correct; only minor detail is not as clear as it could be;
  no misunderstanding.
- B: at least one module purpose, contents, role, or organization gap
  cannot be recovered without guessing.
- C: several such gaps, or a hidden layout is required
  to understand the module.
- D: not practically reviewable; for example, a flat module with a
  large ungrouped item list, or size and disorganization that require
  reconstructing the structure before the docs can be judged.
- E, F: worse; contradictory docs or no way to understand the module.

";

/// Review instructions included at the top of every function input.
pub(crate) const FUNCTION_REVIEW_GUIDANCE: &str = "\
## Review guidance

You are reviewing this function in isolation.
Your goal is to find places where a reader or caller could misunderstand
the code semantics, and either document better or clarify the code.
Use only the evidence in this file: crate and module docs,
the target function's docs, signature, and body,
and declarations of directly referenced repo items:
callees, fields, variants, constants, globals, and types.
Referenced function bodies are excluded.
Do not read other function bodies or source files.

Before grading, explain in your own words:
- what the function does (semantics);
- what it requires of callers (preconditions and input meanings);
- what it guarantees (postconditions, side effects, return values).

If that explanation gets semantics, requirements, or guarantees wrong,
the grade is B or below.
The target is not exhaustive documentation;
it is that the body's semantics are clear from the allowed evidence.
Standard Rust semantics, behavior directly visible in the body,
and optional style or documentation polish are not comprehension gaps.
Only flag behavior that callers or readers could misread or cannot
recover from the allowed evidence.
Do not list omitted callee bodies as findings; only flag a contract
that remains unknown from the visible docs and signature.
A missing doc comment for behavior already clear from the body is at
most an A-level detail, not a B/C finding.
Report a finding only when it names a caller-visible ambiguity or
contradiction that the body and visible declarations do not resolve.
Never report omitted callee bodies, hypothetical edge cases, style or
visibility preferences, or test scaffolding.
If no caller-relevant gap remains, write `Findings: none`.

Respond in this format:
1. Explanation: semantics, caller requirements, and guarantees.
2. Grade: S, A, B, C, D, E, or F.
3. Findings: only caller-relevant comprehension gaps, or `none`.

Grades:
- S: perfectly understandable from the allowed evidence;
  explanation is correct; docs are accurate.
- A: clear and correct from docs, body, and callee docs;
  only minor detail is not as clear as it could be; no misunderstanding.
- B: at least one caller-relevant contract cannot be recovered
  without guessing, or the explanation misreads semantics,
  requirements, or guarantees.
- C: several such gaps, or a hidden fixture or helper layout is required
  to understand callers or tests.
- D, E, F: worse; contradictory docs or no way to understand the function.

";

/// Opening instructions for the meta-review input.
pub(crate) const META_REVIEW_PREAMBLE: &str = r#"# Meta-review input

This file coordinates meta-review of isolated reviews for a Rust crate.
The review outputs are listed with their input files, grades, and findings
at the end.
You may read the crate's source files to understand the code and to
verify review explanations and findings during meta-review.
Do not delegate; review all reports yourself.

## Your role

You are the meta-reviewer. For every input/review pair, verify the review
against the input and the crate source, then produce the final summary.

## Reviewing the reviews

For every review output, verify it against its input file and,
where needed, the crate source files:
- Treat the input file as the evidence the reviewer saw.
- Check the explanation's semantics, caller requirements, and guarantees.
- Check every finding is supported by the input or crate source.
- Flag and remove hallucinations, misread code, and claims about code,
  files, or helpers that are not present in the input.
- Flag baseless criticism such as complaints about omitted context,
  external types, or optional style details that do not block comprehension.
- Discard findings about omitted callee bodies, hypothetical edge cases,
  style/visibility in private binary modules, and test scaffolding.
- Verify path and collision claims against the actual output layout.
- For module docs, the Review guidance and item declarations are not docs;
  verify claims that documentation is absent.
- Keep genuine caller-relevant comprehension gaps.
- Reassign the grade per the rubric after corrections.
  If the explanation misreads caller-visible semantics, requirements, or
  guarantees, the grade is B or below. Do not apply that cap to harmless
  wording or counting mistakes.
- Produce a final result for every input, including unchanged grades.

"#;

/// Closing output contract for the meta-review input.
pub(crate) const META_REVIEW_OUTPUT: &str = r#"## Required final output

Return a Markdown report containing:
1. Summary: counts of S/A/B/C/D/E/F grades for functions and module
   docs, and overall assessment.
2. Results table: input path, final grade, and justified key findings.
3. Corrected reviews: each case where a review explanation was wrong,
   hallucinated, or over-critical, and the adjustment made.
4. Aggregated findings: genuine caller-relevant issues grouped by input.
"#;
