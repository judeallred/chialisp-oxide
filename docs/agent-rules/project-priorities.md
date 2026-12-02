# Project priorities

- **December 1, 2026 direction: reach a shareable MVP before adding breadth.**
  A newcomer should understand the claim in a minute and write, run and
  simulator-spend their own puzzle in ten. Until that ships and two or three
  outside people have tried it, prefer, in order: the first-run path
  (`cargo chialisp-oxide new|run|spend`, install without a clone, the
  out-of-tree CI job), the Rust-subset cliffs that real authoring trials hit
  (with diagnostics that say what to write instead), a short honest front door
  (README, landing page, quickstart), and finishing the CAT-in-Sage tutorial
  (#13). Do not add new corpus puzzles, tracks, proof lanes or studies in this
  phase. The registry (#21), GUI/live lifecycle (#12), chain-space studies
  (#22, #23), EVM/Solana lessons (#18, #19), XCHandles (#15), continuations
  (#16), games (#11) and optimizer work (#6) are deferred, not cancelled;
  publish the measured size gap plainly instead of chasing it now. The older
  entries below record how the project got here.
- Keep `README.md` short. Detailed counts and claim scope belong in
  `docs/evidence-summary.md`, `docs/roadmap.md` and the generated site pages.
- CI has two workflows. "Quick checks" runs on every push and pull request:
  formatting, Clippy, the Cargo subcommand's tests and the README's from-Git
  first-run on Linux and macOS. "Compiler and verification" is the complete
  evidence replay; it runs for `main`, where Pages waits for it, and on demand
  with `gh workflow run check.yml --ref BRANCH`. Run it for a branch that
  changes compiler, corpus or evidence files before merging to `main`.
- Follow the owner's October 20 direction: correctness, readable Rust authoring,
  validated puzzle coverage, security testing, and documentation take priority
  over further compiler cost optimization.
- Review the open beads (`bd ready`; see [issue-tracking.md](issue-tracking.md)) alongside `docs/roadmap.md` before selecting the
  next milestone. Record dependencies and incomplete acceptance criteria honestly.
- Validation guides (#24), Chialisp syntax highlighting (#8) and agent
  authoring/discovery (#25) have shipped. Actual Codex and Claude Code
  fresh-clone trials are recorded in `docs/agent-documentation.md`.
- The original boomerang puzzle (#9) shipped with five-build committed-instance
  and separate source-mutation evidence, exact-commit CI, Pages and live checks;
  the issue is closed. #21 now includes source-aware Cargo receipts, exact local
  locks, observed mainnet inspection, reviewed standard/p2-puzzle-hash host
  bindings and a normal Cargo dependency-by-hash spend example. Broader nominal
  dependency support and registry integration remain open. Continue with #12's
  shared CLI/GUI lifecycle and real testnet evidence, then the later stateful
  puzzle tracks; keep full issue acceptance explicit. Use issue dependencies to
  order larger work.
- The local #12 companion shares fresh validated recipes, simulator journals and
  commands between CLI and GUI; see `docs/lifecycle.md`. Its read-only HTTPS
  observer remains separate from those adapters. The separate live CLI and loopback GUI have executed Testnet11 funding,
  submission, monitoring and interruption recovery. Closed CAT issuance and Sage
  discovery also have an executed trial; CAT wallet transfer and complete issue
  acceptance remain open. The shared Rust adapters now include a purpose-specific
  batch-one continuation session with fresh source checks, standard-wallet funding,
  fee sponsorship and durable recovery. Its local simulator evidence is separate
  from the earlier Python Testnet11 trial. Local fixtures need no wallet.
- Keep #14's counter and fixed two-name registry demonstrations separate from
  canonical protocol ports. The registry adds actual SLOT creator/current-spender
  bindings, isolated consumed-slot rejection and own-root Rust omission controls;
  see `docs/action-registry.md`. Count its base, native, template and mutation SDK
  lanes separately. Registry #14 is closed after exact-commit CI, Pages and live checks at
  `72d3c092ff5ff4084d68cf918122315f27c8fb76`. Continue with #15 XCHandles
  and #16 authenticated continuations after publishing the wallet integration.
- Keep optimization (#6) and chain/node space studies (#22, #23) active at a lower
  priority. Preserve measured regressions and existing optimization checks.
- Publish coherent, verified increments. Do not close an issue until its actual
  acceptance criteria are met, including live deployment or external-tool checks
  when requested. A plan or source catalog is not an implemented puzzle.
- Puzzle authors should start at `docs/llms.md`; compiler contributors also follow
  `AGENTS.md` and the relevant semantic rules.
