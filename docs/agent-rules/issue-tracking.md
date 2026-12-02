# Issue tracking with Beads

Work is tracked with [Beads](https://github.com/steveyegge/beads) (`bd`), in
the `.beads/` directory of this repository. GitHub issues are no longer the
working tracker.

- Run `bd prime` at the start of a session for the current workflow reference,
  then `bd ready` to see open work with no unfinished blockers, highest
  priority first.
- Claim before starting (`bd update ID --claim`), close with a reason when the
  actual acceptance criteria are met (`bd close ID --reason "..."`), and file
  what you discover instead of leaving it in prose (`bd create "Title" --type
  task|bug|feature|chore --priority 0-4 --description "..."`). Link real
  blockers with `bd dep add BLOCKED BLOCKER`. Use `--json` when reading
  programmatically.
- IDs are `oxide-N`. `oxide-1` to `oxide-33` are the GitHub issues with the
  same numbers, imported on December 2, 2026 with their bodies, labels and
  open/closed state; each keeps its GitHub URL as its external reference.
  GitHub comments were not imported, so read the linked issue for discussion
  that predates the import. New beads continue the numbering with an explicit
  `--id oxide-N`, or take the generated hash ID.
- Priorities follow [project-priorities.md](project-priorities.md): P1 is the
  current MVP work, P2 is useful and smaller, P3 is deferred, P4 is background
  study. Change a priority only when that file changes or the owner says so.
- Two labels carry scheduling facts. `needs-compute` marks work that cannot
  land without heavy local computation, usually a full evidence capture; such
  beads are deferred (`bd defer`) and return with `bd undefer` only when the
  owner says compute is available. `needs-owner` marks work waiting on the
  owner: a wallet action, a decision, or people outside the project. Prepared
  branches are named in the bead's notes.
- A commit that touches only `.beads/` skips both CI workflows.
- The database is an embedded Dolt store under `.beads/embeddeddolt/`, which is
  not committed. `.beads/issues.jsonl` is the committed, reviewable copy:
  refresh it with `bd export -o .beads/issues.jsonl` and commit it with the
  change that opened, updated or closed a bead. In a fresh clone, run
  `bd init --prefix oxide --from-jsonl --skip-agents --skip-hooks` to rebuild
  the local database from that file.
- Do not install Beads' git hooks or let `bd init`/`bd setup` rewrite
  `AGENTS.md`, `CLAUDE.md` or add editor-specific rule files here: this
  repository keeps one shared instruction set, and commits made during
  evidence captures must stay free of injected trailers. Do not run
  `bd dolt push`, `bd github sync` in push mode or other outward sync unless
  the owner asks; the configured Dolt remote is the public repository.
- A bead is closed by the same standard as before: completed, verified work,
  including live deployment or external-tool checks when the bead asks for
  them. A plan or a source catalog is not an implemented puzzle.
