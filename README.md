# Beedle

Claude Code skills for landing pages and marketing sites: pages that search engines and AI crawlers can read, that a stranger understands in ten seconds, and that claim only what can be proved.

The name comes from Beedle in The Legend of Zelda, the travelling merchant who always has his shop set up where you need it. This is an unofficial fan reference, with no link to Nintendo.

## What it does

- **Builds from a brief.** Each site gets a page brief: the audience, the page's one job, the search phrases, and every claim with its evidence.
- **Writes the words first.** Copy comes before layout, and a section stays only if it answers a real objection.
- **Never invents proof.** A missing testimonial is a missing section, and anything only a person can supply is listed as waiting on them.
- **Audits the built site** with a command, for what a command can decide.
- **Reviews every round.** After each change a fresh reviewer in its own session checks the page as a stranger, a crawler and a sceptic, and returns findings only.

## Install

Follow [INSTALL.md](INSTALL.md), or ask Claude Code to. The skills call the `beedle` binary, so it has to be on your PATH. That needs Rust's `cargo`. From the repo:

```sh
cargo install --path cli
```

## Layout

- `SKILL.md`: the `beedle` skill, which builds or changes a site
- `review/SKILL.md`: the `beedle-review` skill, which starts a review and returns its findings
- `review/method.md`, `review/checklist.md`: how a reviewer works and every check. Only reviewers load these
- `review/round.md`: how each round is reviewed
- `cli/`: the Rust binary, `beedle audit` for the audit, `beedle review` to start a fresh reviewer, and `beedle preview` to show the built site in ultrahand's canvas
- `reference/`: page types, message, SEO, a small theme, and the sources behind the rules
- `tests/fixtures/`: Spotter, a made-up product used as a test site

## Tests

```sh
cargo test --manifest-path cli/Cargo.toml
```

`beedle preview` uses the installed ultrahand plugin's canvas, which changes on its own schedule.
After updating either one, run the check that builds the Spotter site with the installed
ultrahand:

```sh
cargo test --manifest-path cli/Cargo.toml --test preview_cli
```

It fails when ultrahand isn't installed. On a machine without it on purpose, such as CI, set
`BEEDLE_SKIP_ULTRAHAND=1` to skip it. At run time, `beedle preview` checks the
canvas for every part it relies on before building and checks the page it builds. A mismatch or a
build warning stops it with `PREVIEW BROKEN` (exit code 3), names what changed, and leaves no page
to publish.

## License

[MIT](LICENSE)
