# Stof

Stof is just-in-time software: data and logic together in one document that runs anywhere, travels anywhere, and
builds itself as it goes (with intent programming, a model writes a function the first time it runs, and every call
after that is plain code). It's one Rust crate (`stof`, crates.io) with a binding per language, `@formata/stof` (npm,
WebAssembly) and `stof` (PyPI, import `pystof`). It's Limitr's engine, and stof-cli, stof-site, and limitr all depend
on it. `BUILD.md` is the full build and release guide; this file is what to keep in step.

## Ground rules

- **Don't commit or push.** CJ reviews and commits.
- **Generated files are generated.** `project.stof` writes `Cargo.toml`, `pyproject.toml`, and `.github/`
  (`stof run project.stof`). Change `project.stof`, then regenerate; never edit those by hand. Features live in
  `project.stof` too.
- **Stof code follows the Stof skill** (`content/SKILL.md`), Ex. library calls are always `Lib::func(..)`; method
  calls on values use a dot.
- **Every test is meaningful**: it fails when the behavior it names breaks. If something isn't right, leave it out.
- **Plain, specific writing** in docs, comments, and the changelog: what it does and why, no filler.
- Files keep their line endings (most are LF; check a neighbor before writing a new one).

## Generated, never edited by hand

| File | From | How |
| --- | --- | --- |
| `Cargo.toml`, `pyproject.toml`, `.github/workflows/*` | `project.stof` | `stof run project.stof` |
| `official/ai/ai.bstf`, `web/ai_bstf.ts` | the AI package, `official/ai` | `stof run project.stof -a ai` (after any change there) |
| `docs/libs/*.md` | the Rust doc comments on each library | `cargo test` (the `stof_docs` test) |
| `web/skill/`, `plugin/skills/stof/` | `content/SKILL.md`, `docs/libs`, `official/ai/README.md` (as `references/ai.md`) | `npm run skill` in `web` |
| `web/README.md`, `web/LICENSE` | the root ones | `npm run readme` in `web` |
| `web/pkg/` (committed) | the Rust crate, `js` feature | `wasm-pack build` (see `BUILD.md`) |

So a library's docs change in its Rust doc comments, and the AI package's in `official/ai/README.md`; the copies follow.

## Releases: shift left

A release is slow and involved (crates.io, npm, PyPI, the wasm build, then every downstream repo), so each one carries
as much as it can, and there are as few as possible:

- **Fix it in Stof, not around it.** When a downstream repo works around Stof, it says so where it does (a comment
  naming the Stof fix that would remove it), and the fix goes in the next release.
- **Clear the queue before a release.** Gather what's waiting on Stof: the downstream lists (Ex. limitr's Router doc,
  "For the next Stof pass"), the workarounds downstream repos carry, and anything found along the way. Fix what can be
  fixed now; what can't be (it needs a design, or can't be checked here) is written down with why.
- **Each fix is finished when it lands:** its test (checked to fail without the fix), its CHANGELOG entry under
  Unreleased, and its docs. A release is then the version, the generated files, and the builds, not a cleanup pass.
- **Ask before cutting one** whether anything else should go in: one larger release beats two small ones.

## The version, everywhere

A release sets the same version in: `project.stof` (`version`, then regenerate), `web/package.json` and
`web/package-lock.json`, `web/doc.ts` (`StofDoc.VERSION`), and `plugin/.claude-plugin/plugin.json`. The release
workflow checks they match and that the CHANGELOG has the section.

## Every change

- **CHANGELOG.md**: an entry under `## Unreleased` (New or Fixes), written for someone using Stof. A release renames
  the section to the version and adds a one-paragraph summary under it.
- **Docs and skill**: a change people use shows up in the Rust doc comments (library functions), `content/SKILL.md`
  (the language and how to embed it), and `official/ai/README.md` (the AI package). Regenerate the copies.
- **Tests**:
  - `cargo test` (default features) and `cargo test --features full`: CI runs both, and some behavior differs
    between them (Ex. the `bpe` feature).
  - `tests/robustness.rs` fuzzes every `.stof` file, so a new test file is also new fuzz input.
  - The AI package's tests run in `tests/ai.rs`.
  - JavaScript: `node tests/js/check.mjs` after a wasm and `web` build. Python: `python tests/python/smoke.py` after
    installing a wheel.

## After a release, downstream

1. **stof-cli**: its `stof` dependency and its own version (see its AGENTS.md).
2. **stof-site**: `@formata/stof` in `package.json`, and the docs pages for what changed (the site is written by hand;
   check `docs/ai`, `docs/libs`, `docs/learn`, `docs/start`).
3. **limitr**: `@formata/stof` (typescript) and `stof` (python), the stof CLI pinned in its workflows (`STOF_CLI`),
   and its bundled Stof skill (copied from the npm package by `npm run plugin`).

## Layout

- `src/`: the runtime (`model/` graph, formats, and libraries; `parser/`; `runtime/`), and the hosts (`js/`, `py/`).
- `official/ai/`: the `@formata/ai` package, written in Stof (`ai.stof`, `adapters/`, `tests/`, `README.md`).
- `web/`: the TypeScript SDK around the wasm (`doc.ts`, `http.ts`, `ai.ts`).
- `content/SKILL.md`: the Stof skill. `docs/libs/`: library references (generated). `tests/`: Rust integration tests,
  plus the JavaScript and Python checks.
