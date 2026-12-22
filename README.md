# iso_review

Generates self-contained review inputs for the functions and modules of a Rust
crate, optionally runs an isolated LLM review of each input,
and writes summary / guidance in `meta_review.md` for the final reviewer.

## Usage

    iso_review [crate-dir] [--out <dir>]

Defaults are `.` and `iso_review`. Outputs `fn_inputs/`, `mod_inputs/`,
and `meta_review.md` under `--out`; reviews, when an API key is configured,
go to `reviews/`.

## Configuration

Optional settings in `~/.config/iso-review/config` as `key = value` lines:
`api_url`, `model`, `concurrency`. The API key is read from
`~/.config/iso-review/credentials` (mode `0600`).
