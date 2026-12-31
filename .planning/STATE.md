---
gsd_state_version: "1.0"
milestone: v4
status: Reconciled 2026-12-08 - phases 11-17 complete; Phase 19 complete (19-08 closed by PR #169, Phase 18 changelog by PR #165); Phase 18 remainder owned by PumpMuse v5 Phase 3; v5 audit at .planning/milestones/v5-MILESTONE-AUDIT.md
last_updated: "2026-12-08T00:00:00.000Z"
last_activity: 2026-12-08
last_activity_desc: v5 milestone audit (SPE-41359) against main 1de4e556: PRs #173-#201 landed (OD-04 series, serve resilience, halt fixes, Phase 2 gap policy and recorder metadata); paper run in progress to about 2026-12-30; see .planning/milestones/v5-MILESTONE-AUDIT.md
state_head: 1de4e556 (merge of PR #201)
progress:
  total_phases: 14
  completed_phases: 12
  total_plans: 114
  completed_plans: 87
  percent: 76
  blocked_phases: 0
milestone_name: PumpGrok Desk v4
current_phase: 18
stopped_at: Reconciled 2026-11-30. v4 is NOT shipped (the MILESTONES.md "Shipped: 2026-11-22" line is premature): phases 18 and 19 are partially landed on origin/main and their remainder, plus the live-adapter slices, are owned by the PumpMuse v5 program (Linear SPE-41335, phases SPE-41336-41340).
---

paid_rpc_provider: none

# Project State

## Project Reference

See: .planning/PROJECT.md (v3 section). Core value unchanged: the desk runs autonomously in paper mode for 2-4 weeks and produces honest, replayable reports; no code path can move real funds.

## Current Position

Phase: PumpMuse v5 Phase 5 audit (Phase 19 complete; Phase 18 remainder under v5 Phase 3)
Plan: v5 milestone audit & cleanup (Linear SPE-41359); observability SPE-41358
Status: Phases 11-17 complete on origin/main; Phase 19 complete; paper run (v5 Phase 1) in progress; Phase 2 in progress; Phases 3/4 pending gates
Last activity: 2026-12-08 - v5 milestone audit against main 1de4e556 (PRs #173-#201); full record in .planning/milestones/v5-MILESTONE-AUDIT.md

## Reconciliation (2026-11-30)

- origin/main is 053fd57b (merge of PR #169). Local main ee358dc5 is behind origin/main; the 2026-11-26 claims below in the git history of this file (local main 443 ahead, 372 conflict markers in 116 files, phases 13-16 local-only and unpushed) are superseded and no longer true.
- Phases 11-16 are complete and on origin/main.
- Phase 17 is COMPLETE: PRs #98, #99 and #100 merged 2026-11-27. The previously reported absent files are present on main: tests/desk/test_event_desk_holder_flag.py, tests/desk/test_exit_sell_guard.py, tests/desk/test_promotion_cursor_restart.py, plus the Phase 17 CHANGELOG narrative (PR #100).
- Phase 18 is partially landed on origin/main via PRs #157 (18-10), #159 (18-03), #160 (18-04), #161 (18-05), #162 (18-06), #163 (18-06), #164 (18-07), #165 (18-11), #167 (18-08), #168 (18-08). PRs #170 and #171 were closed unmerged (superseded stacked drafts).
- Phase 19 is partially landed on origin/main via PRs #148/#149 (19-04), #156 (HOST-06), #158 (19-07), #166 (19-09), #169 (19-08), #172 (soak guard precursor).
- v4 is not shipped: MILESTONES.md's "Shipped: 2026-11-22" is premature. The PumpMuse v5 program (Linear SPE-41335; phases SPE-41336-41340, sub-issues SPE-41341-41359) owns the v4 remainder and the live path from here.

## Discovery (2026-10-25)

- Milestone: v3 is the only open milestone. ROADMAP.md names it and MILESTONES.md lists v2 as shipped. No conflict.
- Discrepancy resolved: this file and the ROADMAP progress table read "Not started" for phase 6 after phase 6 artifacts existed. Artifacts win; both files now reflect them.
- Artifacts on disk: phase 6 has CONTEXT, PLAN 01-09, SUMMARY 01-09 plus 01b, and VERIFICATION (status gaps_found, corrected in that file). Phase 7 has CONTEXT and PLAN 01-06, with no SUMMARY. Phases 8-10 have no artifacts.
- Gates, verified present in Makefile and pyproject.toml:
  - format and lint: make lint (ruff check; ruff format --check)
  - type check: make typecheck (mypy --strict src/)
  - test: make test (pytest -q)
  - repository check: ./scripts/check.sh
  - replay smoke: uv run pumpgrok run --mode paper --once --replay tests/fixtures/replay/smoke
  - replay hash: uv run pumpgrok verify --fixture smoke-10m, run twice; hashes must match
  - live refusal: uv run pumpgrok run --mode live --once; exit 3 required
  - gateway: cd services/desk-gateway && uv run pytest -q
  - gate runner: python3 ci/gates/run_all.py --bot bot-00-chief --base origin/main --receipt .receipts/bot-00-chief/phase-N.json (G-1 to G-7)
  - dependency audit: make audit (pip-audit). Run at milestone close, not per phase.
  - build: defined by Dockerfile and docker-compose.yml; no make target; not run per phase; manual.
  - Absent gates: none. Format, lint, type check and test all exist.
- TODO source: no tracked TODO file. Zero TODO, FIXME, HACK or XXX markers in src, tests, ci, scripts, services, skills, agents or contracts. TODO and FIXME text in docs/ and the v2 archive is historical design text, not active items. The TODO items are the session tracker, mapped below.

## TODO mapping

| TODO item | Disposition |
- Backlog source: no tracked backlog file. Zero task-marker words in src, tests, ci, scripts, services, skills, agents or contracts. Those words appear in docs/ and the v2 archive as historical design text, not active items. The open items are the session tracker, mapped below.

## Backlog mapping

| Backlog item | Disposition |
|---|---|
| Close v2 open items: R65 bonding-curve probe | Phase 6 INT-10. Probe script added; records ASSUMED with the exact error. VERIFIED needs a bonding-curve account, which was not supplied. |
| Close v2 open items: G-4 consumer acks | Human action outside code. Backlog (out of scope in REQUIREMENTS.md). |
| Close v2 open items: Phase 3 pending human items | TOOL-002 naming accepted; bonding-curve layout stays ASSUMED (see R65). Backlog. |
| Code quality: fix R28 float money in engine and other packages | Phase 6 INT-01 done on branch. Residual float constant CURVE_COMPLETION_SOL (engine/monitor.py:46) backlogged. |
| Code quality: decompose oversized modules with replay hash unchanged | Phase 6 INT-08 covers three functions. Wider decomposition backlogged (not in v3 requirements). |
| Create CLAUDE.md at repo root | Phase 7 DOC-01 (plan 07-01, wave 1). |
| Upgrade AGENTS.md | Phase 7 DOC-02 (plan 07-02, wave 2). |
| Upgrade README, ARCHITECTURE, SETUP, docs banners, CHANGELOG | Phase 7 DOC-03 and DOC-04 (plans 07-03 to 07-06). |
| Autonomy: verify autonomous-paper level end to end on replay | Phase 8 PAP-03. |
| Backtesting harness: holdout, walk-forward, trial count, byte-identical reports | Phase 8 BT-01 to BT-07. |
| Paper evaluation: backtest-to-paper divergence check | Phase 8 PAP-01 to PAP-03. |
| Strategy upgrade: propose-only candidates; auto-promotion after amendment | Phase 9 UPG-01 to UPG-06. |
| Live path: keep disabled, verify gate tests | Phase 10 LIV-01 and LIV-02. |

## Dependency levels and scheduling

- Level 0: phase 6. Closed 2026-10-26 with owner-approved deviations; the phase PR is pending.
- Level 1: phase 7. Phase 8 also depends only on phase 6, but runs after phase 7 in ROADMAP numeric order. Both edit CHANGELOG.md, so they are serialized.
- Level 2: phase 9 (depends on phase 8). Level 3: phase 10 (depends on phase 9).
- Rule: sequential by phase number. Parallelism only inside a wave of file-disjoint plans. The orchestrator is the only writer of this file and ROADMAP.md.

## Pauses and blockers (owner decisions)

1. Phase 6 receipt approved_by: resolved 2026-10-26. approved_by is human:SomeRandmGuyy, the approver the owner selected.
2. G-1 and G-2 route: resolved 2026-10-26. Route A chosen: a PR-bound owner waiver for G-1, G-2 and G-5/6 in .github/workflows/gates.yml, for the phase PR only (criterion 17). Route B and the re-own to CHIEF were declined. The 170 foreign-owned paths stay foreign-owned until a follow-up change.
3. Tracker rows: Linear rows stay skipped (owner decision: free issue quota exceeded). ultrathink-kickoff track complete was not run, because it would create Linear rows. Notion rows exist.
4. Ship: invoked after the closure records. The two rule gaps (verification status and roadmap completion) are cleared by the records. The phase PR is the remaining step.

## Decisions

- Clarification q1 (live scope): settled by the approved v3 roadmap. Paper execution and risk code are in scope. Live stays refused (Phase 10). No live-adapter enablement.
- Clarification q2 (commits): one local commit per verified unit on the integration branch. No push. No branch deletion (AGENTS.md).
- Clarification q3 (pauses): pause only for categories a, b and c. Safe defaults otherwise.
- Phase commands run as orchestrated gsd-planner, gsd-executor, gsd-plan-checker and gsd-verifier subagents, not flat Skill() calls. Artifacts follow GSD formats. Recorded deviation.
- Phase 7 plan corrections, recorded in each SUMMARY:
  - OVERRIDE-A: the README version is 0.1.0. Plan 07-03's "plugin pack stays 1.0.0" is superseded by criterion 6.
  - OVERRIDE-B: VENDOR_PIN keeps the pin. The vendored snapshot was deleted in Phase 4, so criterion 6's snapshot clause cannot hold literally. The test asserts the pin and the retirement statement instead.
  - OVERRIDE-C: manifest descriptions say ten-seat.
- Phase 6 verification correction: criterion 17 is a FAIL, not a PASS. Criteria 1 and 11d were fixed at e770602. See 06-VERIFICATION.md.
- Phase 6 verification correction: criterion 17 is a FAIL, not a PASS. Criteria 1 and 11d were fixed at e770602. See .planning/milestones/v3-phases/06-integrity-closure/06-VERIFICATION.md.
- Phase 7 gates at HEAD 8e32f14: lint, typecheck, full test, check.sh, verify_doc_commands.sh and the smoke replay exit 0. The smoke-10m events.hash is b69c29593954129b52a8c9ab1cad390441b7b356dd482b8c7a4345bea55ad32d on both runs, identical to Phase 6. Live run exits 3. Criterion 5 is narrowed to the offline subset and recorded as such.
- Phase 7 execution incidents: four executor runs wrote into the main checkout (07-04 first attempt, 07-03, 07-05, 07-06). Each write was reverted or moved to its worktree, and main was checked clean after every merge. Briefs now require absolute worktree paths and no angle brackets, because angle brackets in task text caused dispatch to fail.
- Phase 8 correction set: the first Phase 8 evaluator scored candidates with a SHA-256 digest of the seed, parameter hash and fold ids. No fills fed it, and the report showed zero fees and no metrics. That was a fabricated evaluator. The correction set (08-08 to 08-10, see 08-CORRECTION.md) replaced it with replayed net realized lamports, measured metrics, and conservative eligibility (promotion_eligible false without a passing paper comparison). The plan checker had not caught it; its checklist now includes a hash-as-score check.
- Phase 8 result: smoke-10m replay hash unchanged (b69c29593954129b52a8c9ab1cad390441b7b356dd482b8c7a4345bea55ad32d). Per-fill fields are in memory only (G-10), so the ledger bytes did not change. Criterion 12's rationale wording is inaccurate; the recording obligation is met.
- gsd-autonomous run defaults (graph ut-mvocrh76-02f3c9a9): q1 touched code plus mapped TODOs; q2 current milestone only; q3 defer unmapped TODOs; q4 only paths a phase names. Disclosure: the decomposition edited risk/engine and execution/paper_adapter, which are safety paths, under the TODO scope. The changes are moves only, with gates green. The owner should accept or revert them.
- Phase 6 routing decision: G-1 showed 170 foreign paths on the 223-commit branch (RISK 128, sniper 13, signal 12, rug 9, journal 3, scout 3, exit 2). The decomposition contributed 26: cli 10 and risk engine 6 owned by bot-02-risk, and paper_adapter 10 owned by bot-04-sniper. Route B as written (re-own all to CHIEF) was declined, because CHIEF never trades. The owner chose Hold, and Phase 6 stays gaps_found. The owner had already accepted the decomposition.
- Ship readiness format (2026-10-26): ultrathink-ship reads phase completion from the YAML frontmatter status of each *-VERIFICATION.md and ignores body text. The v3 reports for phases 6-10 were re-verified at da6c071 and rewritten with that frontmatter (commit d542c72). The earlier 0/5 count was this format gap, not a verification failure. Assess now reports completedPhases 4 of 5, with Phase 6 as the only gap.
- Owner closure 2026-10-26: Phase 6 closes with two owner-approved deviations (PROJECT V3-5). approved_by human:SomeRandmGuyy. Criterion 17: CI waiver for the phase PR only. Criterion 16: ready PR merged on green CI and Greptile 5/5. Squash merge (ship default).
- Owner decision 2026-11-12 (HITL answer): the Phase 6 CI waiver for PR 16 in .github/workflows/gates.yml is approved, so G-1, G-2 and G-5/6 are skipped for that PR only. This records the owner's decision; it does not make the gates pass. The waiver stays PR-bound and must be removed in the same change as the milestone waiver, per the deferred list above. Owner: human (HITL reply, 2026-11-12).
- Owner decision 2026-11-12 (HITL answers): scope is all milestones on the rerun branch, with blocked phases accepted as deferred (Q1, settled earlier). Milestone completion needs only a zero-gap audit, with no separate owner sign-off (Q3 answer: audit-enough). Cleanup is temp-only (Q2).
- Owner decision 2026-11-12 (HITL answer, live scope): live-path code MAY be edited with per-change human sign-off. Live stays refused and no live adapter is registered; this does not lift the paper-only constraint of the approved v3 roadmap (Phase 10, precondition 8). Plugin version stays 0.1.0: commit 8a01a67 aligned the manifests to pyproject.toml under DOC-03 (deliberate, not reverted). The marketplace files were restored to origin/main in the follow-up commit that fixed the DOC-03 mismatch.
- Applied defaults 2026-11-12 (only for questions the owner did not answer): "use the latest version" is read as the gsd-autonomous tooling only, with no project dependency or runtime upgrade; no compliance checklist beyond the stated quality bar applies. The blocked-phase policy is not a default: the owner answered accept-deferred (see line 107).

## Deferred and backlog (not in v3 requirements)

- Resolved in this run: the float SOL completion constant is gone. monitor.py and its characterization test use integer lamports only (R28, commit 968a733).
- Resolved in this run: the four oversized modules (paper_adapter, cli, scheduler, risk engine) are now packages, and no module in them exceeds 800 lines. Gates are green at 7a0b6eb with the replay hash unchanged, and no suppression marker was added. Other large modules were not decomposed.
- Phase 3 human actions: G-4 consumer acknowledgements; live bonding-curve confirmation (needs an account).
- Omega CI migration (commits 5b5d6a1 and 9772655): owner sign-off needed. Recorded in CHANGELOG under phase 6.
- The PR 14 waiver in .github/workflows/gates.yml is stale, since PR 14 merged. Remove it in the same change as the milestone waiver.
- Criterion 16 (draft PR) conflicts with the owner's ready-PR decision. Requirement text unchanged.

## Deferred Items (carried from v2 audit)

v2 audit tech_debt carried forward at v2 close (.planning/milestones/v2-MILESTONE-AUDIT.md). Status `deferred-to-v3` means a v3 requirement covers the item; `deferred-beyond-v3` means none does.

| Source | Item | Status | Maps to |
|--------|------|--------|---------|
| phase 4 | Trailing-stop peaks are held in memory; a serve restart re-learns them | deferred-to-v3 | INT-09 |
| phase 4 | Replay and serve hold the last curve tick after the recording ends (fixture semantics) | deferred-beyond-v3 | none |
| phase 4 | A recorded tick inside an order's latency window is skipped by the timeline; the confirmation read sees the latest tick | deferred-beyond-v3 | none |
| phase 4 | PaperAdapter.mark_to_market (per mint) keeps original stamping; replay uses the combined mark, any live caller would mix marks | deferred-beyond-v3 | none (live caller out of scope) |
| phase 4 | A held mint that stops ticking blocks buys after the 60 s staleness limit (by design) | deferred-beyond-v3 | none (by design) |
| phase 4 | Ledger-mark fallback closed before the change reported venue fee 0; marks after it carry the venue fee | deferred-to-v3 | INT-07 |
| phase 4 | bot-06-exit roster exec.place input does not list exit_reason; the gateway refuses rule sells over HTTP | deferred-beyond-v3 | Out of Scope (human-owned roster) |
| phase 5 | Kill channel: a pending KILL and the request offset live in memory until commit | deferred-beyond-v3 | none (v2 next goal) |
| phase 5 | Telegram getUpdates behaviour (webhook 409, group chats, bot privacy mode) is not verified without a live bot | deferred-beyond-v3 | Out of Scope (Telegram live verification) |
| phase 5 | The gateway kill poll can block its owner loop up to 2 s every 5 s during a Telegram outage | deferred-beyond-v3 | none |
| phase 5 | Flatten barrier is in-process only; a cross-process flatten does not wait | deferred-beyond-v3 | none |
| phase 5 | killswitch flatten exits 6 with flatten_status incomplete; exit 5 is not implemented | deferred-beyond-v3 | none |
| phase 5 | Container: DESK_GATEWAY_REPO_ROOT is set by the image; overriding it to /app brings back the missing desk-tool files | deferred-beyond-v3 | none |
| phase 5 | Two roots under ./var by decision (ledger var/ledger.sqlite, kill latch var/desk/KILLSWITCH) | deferred-beyond-v3 | none (owner decision, no action) |
| process | PR 9 shipped with --ignore-gsd by owner decision (recorded in its PR body) | deferred-beyond-v3 | none (recorded) |
| process | One-time gate waivers for PR 6, PR 8, PR 9 (all merged) and PR 11; remove PR 11's waiver after its merge | deferred-beyond-v3 | none (owner action) |
| process | Omega CI runner migration (main 5b5d6a1, 9772655) was merged by another seat and not reviewed in the v2 audit | deferred-beyond-v3 | none (needs a separate review) |
| process | Planning on main was stale until the v2 closeout merged | resolved | v2 archive on main; this branch starts from it |

## Session Continuity

- Last update: 2026-10-26, after the Phase 6 closure records (receipt, verification, PROJECT V3-5, requirements, roadmap, CHANGELOG).
- Resume: read this file, then .planning/phases/06-integrity-closure/06-VERIFICATION.md (passed, owner closure). The ship PR is the only remaining step.
- Next: ultrathink-ship. Open the ready PR into main, add the PR-number waiver to .github/workflows/gates.yml, run the Greptile loop capped at three fix cycles, then merge only through ultrathink-ship. Then verify main and record with ultrathink-sync.

## Phase 11 close (v4, plan 11-11)

- Close record: .planning/phases/11-engineering-foundation-and-quality/11-VERIFICATION.md (chief-owned). Receipt: .receipts/bot-00-chief/v4-p11-close.json. approved_by human:SomeRandmGuyy recorded 2026-11-03 (approve_55); PR #55 merged the same day.
- Base: origin/main 8e8c4c3 (PR #54). Tag v4-base: 09f83be (merge of PR #17).
- Hash evidence, events.hash, identical before and after Phase 11:
  - smoke-10m: b69c29593954129b52a8c9ab1cad390441b7b356dd482b8c7a4345bea55ad32d (before and after). Pin: tests/replay/test_replay_hash_pin.py.
  - trading smoke: bdcbe2d321eea3e4ff814e91434f5ffb8ab84963cea1237c2f453500f5093e54 (before and after). Pin: tests/fixtures/replay/pins/trading_smoke.json, rows in trading_smoke_rows.json. The trading hash moves only in plan 15-01.
- Merged to main in Phase 11 (merge SHAs from git): #34 66a1714, #35 0d0da21, #36 ffeeb0f, #37 cf3b168, #38 67a7110, #39 c7ef904, #41 26e4875, #42 3182763, #43 45f0b7e, #44 41c1f5d, #45 c2a7973, #46 42cffd9, #47 61b39af, #48 76a898a, #49 c6317b8, #50 e5c9eef, #51 549ebb9, #52 46b9315, #53 e8c51aa, #54 8e8c4c3.
- Resolved: INT-10. scripts/probe_curve_layout.py writes DECODED_PENDING_REVIEW and never VERIFIED (PRs #59 and #60, merged 2026-11-06). Stale-branch deletion: listed as open here; the owner approved it, and this record does not verify that it was carried out.
- Fixed in Phase 11: the desk-gateway mypy error, fixed in PR #49 (c6317b8).

## Session Continuity

- Last update: 2026-11-08, Phase 12 ship checkpoint on bot-00-chief/phase-12-event-runtime.
- Resume: read .planning/phases/12-event-runtime-core/12-VERIFICATION.md. Next: the owner approves the three v4-p12 receipts and the PRs merge; then Phase 13 starts.
- Owner decisions outstanding: approved_by on the three v4-p12 receipts (G-2) before any merge; which Hermes cron jobs become event triggers before Phase 14 planning (q2).
- ultrathink BUILD_PROMPT (2026-11-08 uplift): reconciled to the v4 roadmap. Its testnet/devnet mode, airdrop funding, wallet key loading and mainnet enable path are not adopted; they conflict with the 2026-11-08 operator answers and the PROJECT security constraints.

## Autonomous run ut-8a40d0d875-bac7f745 (v3 closeout)

- Run start: 2026-11-01T05:49:18Z. Session 01a18b55-88d2-77ca-ade2-cca68b9e2d06. Graph ut-8a40d0d875-bac7f745.
- Branch: bot-00-chief/v3-closeout, cut from origin/main 1cfd86a in worktree /root/src/repos/pumpgrok-wt/v3-closeout. The phase-6 checkout is superseded and was not used.
- Pre-run snapshot: .planning/pre-run-snapshot/ (ROADMAP.md and STATE.md copies verified by cmp, planning file list, git status, hashes). Scratch: removed in cleanup, never committed.
- Start state: worktree clean. No STATE entry records another active run. The substrate lists another omp graph (ut-8dd6e76c49-d129de1d) as Implementing; it is not recorded here, so it is noted and not treated as an active run in this file.
- Tracking: Notion Task set to Implementing. Linear NOT_RUN: the free issue limit is reached (user chose Notion only).
- User decisions (source user): proceed alongside the claude-code handoff, which this run supersedes; fresh bot branch from origin/main; archive after a passing audit; auto-merge at 5/5 through ultrathink-ship; readiness visibility deferred to a follow-up (PARKED).
- Repository decision (source repository): milestone scope is v3 only. ROADMAP.md lists no next milestone.
- Frozen phase list: none remaining. Phases 6-10 are Complete with CONTEXT, PLAN, SUMMARY and VERIFICATION present. Phase count 0; the per-phase wave is skipped and recorded here.
- Baseline (make check on 1cfd86a): PASS. Lint 806 files formatted; typecheck 208 source files clean; test suite passed; pip-audit no known vulnerabilities; prompt, template and event-schema checks clean; check.sh healthy. Pre-existing failures: none.
- Suppression and skip counts (baseline): noqa 33; type: ignore 107; pytest.mark.skip 5; pragma: no cover 10; pragma: allowlist 92; empty except-pass blocks 6.
- Backlog inventory: .planning/BACKLOG-INVENTORY.md. 28 marker lines, all historical text in docs and planning records; none in source, tests, ci or scripts. Categories: IN_PHASE 0, ACTIONABLE 0, DECISION_NEEDED 0, PARKED 28, STALE 0.
- Tracker items for this branch: SETUP.md section 8 is verified false (vendor/ absent; scout pipeline not implemented, exit 5). Classified ACTIONABLE and corrected in this run. Readiness visibility: PARKED. Other tracker items belong to other branches or repositories and stay PARKED with their owner decisions listed.
- Completed 2026-11-19: PR #27 merged as 0ca794d (2026-11-01T19:23:16Z); PR #28 (waiver) merged as 9588bc0 and PR #29 (follow-up receipt) as 41416777. CI check run 41316698165 green on head 85e3e0d. Milestone audit status tech_debt, accepted by the owner. Tag v3 (annotated 223d2ca, peels to 85e3e0d) pushed to origin on owner approval. Scratch worktree v3-closeout removed; local branch bot-02-risk/gate-waiver-pr-27 deleted at 9970524 with backup ref refs/backup/bot-02-risk/gate-waiver-pr-27-pre-delete. The ten foreign G-1 files from PR #27 were reviewed by their owning seats on 2026-11-19: bot-02-risk needs changes (ARCHITECTURE.md), bot-04-sniper accepts with four non-blocking nits, bot-09-journal needs one owner decision on the scout pipeline rule (rules/pumpgrok-team.mdc line 44).

## Operator Next Steps

- Start the next milestone with /gsd-new-milestone

## Pumpgrok WEB3 upgrade — Wave 2 (2026-12-30)

- U2.0 base-fix LANDED: PR #302 (gate runner pin, bot-02-risk) and PR #303 (spike T201 noqa, bot-00-chief) merged; main CI green end to end at ae3e49b4 (check, gates, gate-self-test all SUCCESS on PR #303; gate-self-test SUCCESS on the #302 push run).
- U2.1 framework + DataSource protocol freeze: PR #304 open (bot-02-risk/w2-u21-framework). Code complete and locally proven: 10 framework tests, mypy strict clean, neighbouring trees (datafeed/core/degradation/safety) 1566 passed. Awaiting CI.
- U2.2–U2.6 adapters: PR #305 open, stacked on #304 (bot-02-risk/w2-u22-u26-adapters). 20 adapter tests including fault injection. Live keyless smoke 2026-12-30: solana_rpc live OK (slot 487656947), jupiter live quote OK, pumpportal_ws live frames OK, xai_grok disabled with the missing key named (keyless posture), pumpfun_rest live leg blocked source-side (frontend-api.pump.fun 530; v2 403, v3 404) and fixture-proven.
- BLOCK (external): GitHub Actions stopped executing jobs org-wide at ~04:35Z on 2026-12-30 — every job fails in ~7s with 0 steps and no runner assigned (reproduced on swcstudiospace/Cosmo run 52681576675). PRs #304/#305 merge when Actions executes again and their checks are green.
- Boundaries held: paper-first; no file under src/pumpgrok/execution/live or services/desk-signer touched; keyless only; fixtures local-only.
- Next: Wave 3 (data integrity — receipt/integrity chain) once Wave 2 lands.

## Pumpgrok WEB3 upgrade — Wave 3 (2026-12-31)

- U3.1 source-fed tapes in PR #312 (Wave 3 code): `src/pumpgrok/strategies/source_feed.py` bridges the frozen DataSource protocol (Wave 2) to the strategy tape. A tape builds only from a healthy, fresh source: DOWN refuses with the health detail named, a stale fetch refuses with the age and budget named (`FeedPaused`), and an empty source raises the protocol's own `DataStale`. `RecordedDataSource` serves recorded tick corpora through the same protocol, so scripted evaluation needs no network.
- U3.2 evaluation wiring in PR #312 (Wave 3 code): `evaluate_strategy` in `src/pumpgrok/strategies/paper_session.py` drives a registered strategy over a tape through the one runtime and grades the run into a promotion `EvidenceView`, eligible only when every intent sits inside the coded size cap.
- U3.3 paper execution + coded risk parameters in PR #312 (Wave 3 code): `PaperSession` executes strategy intents as ledgered paper fills (`FillRecorded` / `PositionOpened` / `PositionClosed`) under the coded parameters — per-trade cap = `max_trade_fraction` (0.02 of paper equity) enforced at execution, daily-loss halt at the capped `daily_loss_halt_fraction` (INV-C-06), latched as a `HaltSet` row and read back through the stop-state reader, so a halted ledger refuses the next session. A budget carrying either paper-only exemption override (`paper_daily_loss_halt_fraction` / `paper_drawdown_halt_fraction`) is refused at construction: the strategy path has no exemption switches.
- Review round 1 (PR #311, incumbent 5/5, driver shadow 4/5): F-1 (aggregate exposure / cash sufficiency) and F-2 (freshness cross-check) raised as minors and FIXED in PR #312 — buys now refuse past available cash, evaluation grades the aggregate against equity, and build_tape cross-checks served records against the source's own freshness claim. PR #311 was closed unmerged only because its branch name violated the G-1 seat convention (the gates check failure); the identical head re-opened as this PR on the compliant branch.
- Checks: tests/strategies/test_paper_session.py (14 tests: bridge gates incl. freshness-claim cross-checks, exemption refusal, cap + aggregate grading, ledgered fills, cash-sufficiency bound, halt trip + latch, pre-set kill refusal); neighbouring trees green; ruff + mypy strict clean on the new modules.
- Boundaries held: paper-first; the live path stays dormant and unarmed; no file under src/pumpgrok/execution/live or services/desk-signer touched (git diff empty); keyless only; fixtures local-only.
- Follow-up disposition (PR #305's waiver-noted gates + Gitleaks FAILs): not reproducing — main's post-merge push runs at 7f8b7d43 show Quality Gates and Security PR Gate SUCCESS with #305's content included, and this PR's CI runs the same checks on the Wave 3 head. The failures stand recorded on #305 as outage-era/waiver history, not as live defects.
- Next: Wave 4 (Muse-machine runtime — supervised bounded operator-started paper runs) opens now that Wave 3 has landed; it consumes these sessions unchanged.

## Pumpgrok WEB3 upgrade — Wave 4 (2026-12-31)

- U4.1 systemd user units in PR #314: `deploy/systemd/user/pumpgrok-paper-run.service` (+ operator README) runs one bounded paper session under the user manager. The posture is the design: no `[Install]` section (the unit is `static` — it cannot be enabled, so nothing starts it at boot or login), `Restart=no` (a stopped, finished or failed run is never resurrected — built against the recorded 2026-12-22 failure, where a guardian hook resurrected the stopped live-serve mid-takedown), no timer or watcher, `CPUQuota=100%`, `MemoryHigh=768M`, `MemoryMax=1G`, `TasksMax=128`, `StateDirectory`/`LogsDirectory` naming the state and log locations. The posture is regression-locked by `tests/runtime/test_units.py`, which parses the shipped unit text. Companion PR #315 landed first: `deploy/**` -> bot-02-risk in ownership.yaml, because PR CI validates the manifest overlaid from the base branch and the unit file was UNOWNED there.
- U4.2 supervisor configuration + bounds in PR #314: `src/pumpgrok/runtime/` — `RuntimeConfig` carries the operational configuration sized to the Muse machine (~1.5 vCPU / ~8 GiB, Wave 1 census), environment-overridable under `PUMPGROK_RUNTIME__*`, validated fail-closed (non-positive bounds, non-finite durations and unknown strategy ids are configuration errors naming the field). Safety parameters are not configuration: the runner builds the `RiskBudget` from its coded defaults and wires no exemption switches. One run = ledger-first reconcile (`LedgerStore.verify()`; a chain that does not verify refuses the run, exit 2, nothing appended — failed reconcile means no resumption, proven against a forged-hash row) -> tape build through the frozen Wave 2 DataSource protocol gated on the source's own health contract (DOWN refuses with the detail named; stale refuses with age and budget named) -> the Wave 3 paper session inside the bounds: `max_steps` (tape sliced up front), `max_seconds` and the state-directory disk cap (stop gate at tick boundaries, cause recorded). All time reads go through an injected `pumpgrok.replay.clock.Clock` (INV-S-13; the repo safety guards ban the time module outside replay/clock.py) — timestamps via `utc_iso()`, the deadline via `monotonic()`, tick pacing via the stop gate's `Event.wait`, so an operator stop (SIGTERM/SIGINT, what `systemctl stop` sends) wakes the run immediately and drains it at the boundary with cause `operator stop`. `PaperSession` gained one backwards-compatible addition: an optional `on_step` stop hook (`SessionResult.stopped`).
- U4.3 one status surface in PR #314: the runner is the single writer of `status.json` (atomic replace); `python -m pumpgrok.runtime status` answers runtime state (STOPPED/STARTING/RUNNING/DEGRADED/STOPPING/FAILED), the paper-active strategy, steps/fills/refusals, per-source Health/Freshness in the frozen protocol shapes (serialised as served, no second vocabulary), the last halt and its cause (folded through the same `stop_state` readers the session uses), and measured resource usage (`getrusage`/`/proc`, never estimated) against the configured bounds. A recorded RUNNING whose process is gone renders FAILED with the discrepancy named — a dead run is never presented as running. Status reads validate field types and fail closed on a corrupt file.
- Review + gates: the incumbent fix loop's round 1 (two commits on the branch) landed four correct fixes — DOWN-health tape refusal (previously only PAUSED/STALE were gated), finite-float config validation, `/proc` stat parsing for comm values with spaces/parens, fail-closed snapshot type validation — dispositioned and kept by the originating session, whose fix-up restored the complexity-lint limits the loop's changes tripped (C901 x2, PLR0911). CI round 2's safety-guard failures were fixed in code (the Clock refactor above), not in the guards. Final head: all 16 checks PASS; incumbent review verdict a genuine 5/5 (0 findings, driver shadow 5/5); G-1..G-8 pass with receipt `.receipts/bot-02-risk/v4-pumpdesk-w4-muse-runtime.json`.
- Checks: tests/runtime (config, reconcile refusal, step/deadline/operator-stop bounds, halt latch, tape refusals, status surface incl. dead-process correction, unit posture locks) plus the full neighbouring set green locally (safety, strategies, supervisor, cli, ledger); ruff + format + `mypy --strict` clean on the new/edited modules; coverage floor held in CI.
- Muse-machine proof (post-merge, deployment `~/pumpgrok-runtime` at the merge commit 63718dbd, user manager started for the proof in the Muse runtime cell — the cell has no resident user session): run 1 (`run-1798695679-111534`) started via `systemctl --user start`, status showed RUNNING mid-run (steps 21/120, live resources vs bounds), completed 120/120 with 1 ledgered fill (2 ledger events, final paper equity 10,000,416,586 lamports) and the unit returned to inactive with status STOPPED; run 2 (`run-1798695738-118997`) started on the reconciled ledger (events carried 2 -> 4), `systemctl --user stop` mid-run drained it at step 4/120 with stop cause `operator stop`; 22s later the unit was still inactive with no runtime processes — stopped stays stopped. `is-enabled` reports `static`. The cell's user journal collected no entries; the durable run records are `status.json` + the bounded `runs.jsonl`.
- Boundaries held: paper-first; the live path stays dormant and unarmed; no file under src/pumpgrok/execution/live or services/desk-signer touched (git diff empty); keyless only; the tape corpus is operator-supplied state, not repository content.
- Next: Wave 5 (promotion pipeline — paper evidence to a promotion decision) consumes these runs' status surface and run logs; Wave 6 (closeout) thereafter.

## Pumpgrok WEB3 upgrade — Wave 5 (2026-12-31)

- U5.1 serve memory: the root fix for the unbounded WebsocketSession._data growth (2026-12-18 forensic: RSS slope 50–85 MB/min, SIGKILL at ~3.1–3.6 GB on a ~40 min cadence) already landed in PR #220 (queue bounded at 1024, drop-oldest eviction counted in `data_evictions`); Wave 5 took the missing after-measurement on current code. A `serve_once` run in the production composition (live-data paper root, throwaway paths, keyless public endpoints) over a bounded 600 s pump window, VmRSS sampled every 15 s (39 samples / 574 s): RSS 79,712 KB at start, plateau 132,436 → 132,544 KB held flat ~3.5 min mid-run (~0.03 MB/min) under the full firehose, 333,000 counted evictions (the queue stayed at its bound). A late ~+8.5 MB step coincides with a cluster of websocket reconnect/reseed cycles (19 in the window) — a step, not a continuing slope; the monotone-growth-to-OOM defect does not reproduce.
- U5.2 ledger fold performance in PR #317 (+ tests PR #318): `Supervisor.fold_ledger` re-read and re-folded every ledger row on every call, and the serve metrics snapshot calls it per scrape — O(scrapes × rows). Measured on a copy of the preserved live ledger (34,745 rows): 2,526 ms mean per call, every call. The fold now routes through `ledger.fold_cache.IncrementalFold` (the cache the risk engine and paper adapter already use); the genesis key covers source, initial equity and UTC day, so any genesis change restarts from genesis exactly as a fresh fold would. After: 2,297 ms cold, 8–54 ms per repeat call. The dumped state over the preserved ledger is byte-identical before/after (sha256 33ae704d14b8ded44c1813a0dcb679b59a5970d4714f8a28a3b279e1598db244). Tests (PR #318, the G-1 ownership split — `tests/**` is bot-02-risk): identity across interleaved appends, the repeat-fold head-row bound (fails against the pre-change fold), day-rollover restart, genesis-source restart. PR #317: all CI checks PASS, automerged fa99715f; G-1..G-8 pass with receipt `.receipts/bot-00-chief/v4-pumpdesk-w5-u52-fold.json`.
- U5.3 feed resync + mark freshness, measured on the preserved corpus (the desk's last day, 2026-12-21: 4,994 ticks, 279 mints). Before: 2,377 `data_stale` refusals at the stop and exits filled on stale marks (realised stops −45.3% mean against a 30% configured stop; bleed −22.30 SOL). A full-desk evaluation replay over the imported corpus is vacuous — `import_ticks` drops the evidence fields the candidate filter consumes, so no intent forms (146 ledger rows, 0 fills, 0 refusals); recorded as a corpus/import limitation, not a desk result. The after-measurement therefore runs in the price path where the defect lived: the preserved stream replayed through `LivePriceSource` (max_age_s = 10, the production bound) with `curve()` probed for every mint seen after every tick (861,444 probes): served 14,726 (mark ages p50 0.86 s, p95 8.73 s, max 9.999 s), refused-no-fresh-mark 846,718, served older than the 10 s bound: 0. Across 144 mint gaps over 120 s (max 6,137 s) the source refuses rather than serve; the BT-11 gap policy additionally keeps gap-crossing segments out of the backtest ledger.
- In-scope dispositions: the resource-killed session launches of the census era are answered by the Wave 4 runtime unit (bounded resources, `Restart=no`, `status.json` surface) — its Muse-machine proof runs completed inside those bounds, and Wave 6 re-proves it in the closing census; no further Wave 5 build. The per-call full re-fold replaced by PR #317 is deleted, not carried; no other dead code was found in the wave's touched surface.
- Boundaries held: paper-first; the live path stays dormant and unarmed (no file under src/pumpgrok/execution/live or services/desk-signer touched); keyless only; PR #299 untouched; no real funds.
- Next: Wave 6 (proof + close) — the workflow proof table, the closing census against Wave 1, and a repeat clean supervised paper run.

## Pumpgrok WEB3 upgrade — Wave 5 (2026-12-31)

- U5.1 serve memory: the root fix for the unbounded WebsocketSession._data growth (2026-12-18 forensic: RSS slope 50–85 MB/min, SIGKILL at ~3.1–3.6 GB on a ~40 min cadence) already landed in PR #220 (queue bounded at 1024, drop-oldest eviction counted in `data_evictions`); Wave 5 took the missing after-measurement on current code. A `serve_once` run in the production composition (live-data paper root, throwaway paths, keyless public endpoints) over a bounded 600 s pump window, VmRSS sampled every 15 s (39 samples / 574 s): RSS 79,712 KB at start, plateau 132,436 → 132,544 KB held flat ~3.5 min mid-run (~0.03 MB/min) under the full firehose, 333,000 counted evictions (the queue stayed at its bound). A late ~+8.5 MB step coincides with a cluster of websocket reconnect/reseed cycles (19 in the window) — a step, not a continuing slope; the monotone-growth-to-OOM defect does not reproduce.
- U5.2 ledger fold performance in PR #317 (+ tests PR #318): `Supervisor.fold_ledger` re-read and re-folded every ledger row on every call, and the serve metrics snapshot calls it per scrape — O(scrapes × rows). Measured on a copy of the preserved live ledger (34,745 rows): 2,526 ms mean per call, every call. The fold now routes through `ledger.fold_cache.IncrementalFold` (the cache the risk engine and paper adapter already use); the genesis key covers source, initial equity and UTC day, so any genesis change restarts from genesis exactly as a fresh fold would. After: 2,297 ms cold, 8–54 ms per repeat call. The dumped state over the preserved ledger is byte-identical before/after (sha256 33ae704d14b8ded44c1813a0dcb679b59a5970d4714f8a28a3b279e1598db244). Tests (PR #318, the G-1 ownership split — `tests/**` is bot-02-risk): identity across interleaved appends, the repeat-fold head-row bound (fails against the pre-change fold), day-rollover restart, genesis-source restart. PR #317: all CI checks PASS, automerged fa99715f; G-1..G-8 pass with receipt `.receipts/bot-00-chief/v4-pumpdesk-w5-u52-fold.json`.
- U5.3 feed resync + mark freshness, measured on the preserved corpus (the desk's last day, 2026-12-21: 4,994 ticks, 279 mints). Before: 2,377 `data_stale` refusals at the stop and exits filled on stale marks (realised stops −45.3% mean against a 30% configured stop; bleed −22.30 SOL). A full-desk evaluation replay over the imported corpus is vacuous — `import_ticks` drops the evidence fields the candidate filter consumes, so no intent forms (146 ledger rows, 0 fills, 0 refusals); recorded as a corpus/import limitation, not a desk result. The after-measurement therefore runs in the price path where the defect lived: the preserved stream replayed through `LivePriceSource` (max_age_s = 10, the production bound) with `curve()` probed for every mint seen after every tick (861,444 probes): served 14,726 (mark ages p50 0.86 s, p95 8.73 s, max 9.999 s), refused-no-fresh-mark 846,718, served older than the 10 s bound: 0. Across 144 mint gaps over 120 s (max 6,137 s) the source refuses rather than serve; the BT-11 gap policy additionally keeps gap-crossing segments out of the backtest ledger.
- In-scope dispositions: the resource-killed session launches of the census era are answered by the Wave 4 runtime unit (bounded resources, `Restart=no`, `status.json` surface) — its Muse-machine proof runs completed inside those bounds, and Wave 6 re-proves it in the closing census; no further Wave 5 build. The per-call full re-fold replaced by PR #317 is deleted, not carried; no other dead code was found in the wave's touched surface.
- Boundaries held: paper-first; the live path stays dormant and unarmed (no file under src/pumpgrok/execution/live or services/desk-signer touched); keyless only; PR #299 untouched; no real funds.
- Next: Wave 6 (proof + close) — the workflow proof table, the closing census against Wave 1, and a repeat clean supervised paper run.
