# PumpDesk actuarial rewrite — PRD acceptance table (W5 U5.2)

Programme: pumpdesk-actuarial-rewrite-2027-01-02. Criterion → artefact → result,
across all five waves. Sources: the wave landing records (W2-LANDING.md,
W3-LANDING.md, W4-LANDING.md in the programme folder), the merged PRs on
swcstudiospace/PumpDesk main, and the W5 supervised paper run
(dataset w5-paper-20270102, evidence in the Texas run directory
/data/dev/scratch/pumpdesk-actuarial-rewrite-2027-01-02/runs/w5-w5-paper-20270102/).

Result key: MET / PARTIALLY MET / UNMET. Unmet and partial rows are stated
plainly; nothing in this table is upgraded beyond its evidence.

## W2 — Rust core + datasource layer

| Criterion (PRD) | Artefact | Result |
| --- | --- | --- |
| pd-ledger folds window-1: 399 opened / 398 closed (§7 U2.1) | PR #323; W2 verification (20,297 events, hash chain verifies, fixture sha256 8bccf6f8…) | MET |
| pd-core owns all safety math; INTERFACE.md frozen at pd-core-iface/1 (§2, U2.2) | PR #325; crates/pd-core/INTERFACE.md | MET |
| PR #192/#196 exemption mechanism absent from the rewrite (§0, §6) | Exemption grep over crates/ = 0 hits (W2 coordinator verification); conformance refusal in pd-engine validate_definition | MET |
| Recorded halts/sizing reproduced on window-1 fixtures (§2 exit gate) | PR #326; HaltSet 2/2 measured reproduction (daily_loss seq 6327 vs recorded 6383; drawdown 11340 vs 11346 — evaluation-boundary divergence documented, not forced) | MET |
| Replay harness deterministic, byte-identical across two runs (§7 U2.3) | PR #326; sealed session-2027-01-02 replays byte-identical (15,703 bytes, two runs + reload) | MET |
| pd-feed adapters behind the read-only boundary; recorder seals datasets (§3, U2.4) | PR #327; recording session-2027-01-02 (226 events / 226 frames, live public feeds) | MET |
| pumpfun_rest is optional enrichment only, never pricing (R-6) | Feature-gated stub performing no network call; HTTP 530 probe evidence recorded in code and PR | MET (as specified: stub only) |

## W3 — Rattle strategy layer

| Criterion (PRD) | Artefact | Result |
| --- | --- | --- |
| Entry gate: estate Bazel build //gsd green on Texas (§4) | W3-LANDING: 65/65 actions; rattle parity 15/15 | MET |
| pd-engine line protocol over the frozen interface; no safety rule re-implemented (§4, U3.2) | PR #328; 15/15 pd-engine tests (coordinator firsthand) | MET |
| 8 strategy ids ported with differential parity vs the Python originals (§4, U3.3) | PRs #329/#330; parity harness 50 passed / 0 skipped; 7 tick strategies exact; legacy_screening validates and refuses tick-mode by design (no behaviour invented) | MET |
| Cannot-widen-risk proofs: no definition raises sizing, lowers a halt or disables a breaker (§4) | pd-engine validate_definition refusals (§6 + exemption names); 26 invalid definitions refused by both sides in parity | MET |

## W4 — Elixir fleet + self-learning loop

| Criterion (PRD) | Artefact | Result |
| --- | --- | --- |
| Supervision with bounded restart; reconcile-before-action; kill switch latch + human approval clear (§5, U4.1) | PR #332; mix drills (kill mid-position, node restart, crash-loop suspension) | MET |
| Feed degradation to NoNewPositions; operator surface (§5, U4.2) | PR #333; corrupt-feed drill in mix suite | MET |
| Promotion rule: two independent datasets, disjoint generation/promotion sets, inherited floors, hostile degraded run (§5, U4.3) | PR #334; pd-eval 6/6 (refused on one dataset, refused on overlap, promoted on two independent fixture wins, degraded case refused) | MET at fixture scale |
| Real promotion possible (R-7 second real dataset) | Only one real dataset exists (window-1); the W5 live window sealed 21 events / 3 portal frames — far below the 50-closed-trades floor, so it does not qualify | UNMET — promotion remains frozen by the rule itself, as designed; not a defect in the rule |
| Cross-language promotion-rule differential (pd-eval Rust judge vs PdFleet.PromotionRule) | Recorded in W4-LANDING as never built; the two implementations are pinned to the same rule version and fixture shapes only | UNMET (recorded gap) |
| No-live-path build check + operator docs (§5, U4.4) | PR #335; PdFleet.NoLivePath (clean on delivered tree, proven able to fail on a seeded fixture) | MET |

## W5 — Verification + close-out (§8)

| Criterion (PRD §8) | Artefact | Result |
| --- | --- | --- |
| Supervised, bounded, operator-started paper run; manifest recorded in advance | Run manifest.json (dataset w5-paper-20270102, 10 SOL paper equity, bounds, feeds, bots) written before the run; single supervised mix run session, no detached loop | MET |
| Fleet runs against the real pd-engine binary via the Port adapter (W4 open item) | Run results.json: engine_adapter PdFleet.Engine.Port, standard_budget reply served by the compiled binary (sha256 78b5390a…), 5 paper fills sized 200,000,000 lamports (2% of paper equity) by pd-core. The run exposed two Port-path defects (halt_reason nil; adapter default), fixed in PR #336 — opened, awaiting coordinator merge at close-out | PARTIALLY MET (run proven on the fixed tree; PR #336 not yet merged) |
| Feeds: recorded sealed session replay + bounded live public feed window | dataset-recorded-replay/ (session-2027-01-02, hashes in SHA256SUMS.txt) + dataset-live/ (pd-feed-record, 90 s, 2027-01-02T11:45:00Z..11:46:25Z, 21 events, portal_ws + solana_rpc live) | MET |
| Evidence filed per run: ledger export, halt/breaker extract, sealed dataset with hashes | ledger.jsonl + ledger-export.json (28 events), halt-breaker-extract.json (16 events), SHA256SUMS.txt — all in the run directory | MET |
| Drill 1: daily-loss halt fires at 5% | results.json d1: engine verdict halt/daily_loss at 5.1% loss, no_halt at 4%; a daily_loss_halt ledger event then reconciled a fresh bot to inert (bot_inert event) | MET |
| Drill 2: drawdown halt fires at 15% | results.json d2: halt/drawdown at 16% drawdown, no_halt at 14% (day-start set to current equity so only drawdown can fire) | MET |
| Drill 3: kill switch latches fleet-wide; clears only via recorded human approval; seat-shaped clear refused | results.json d3: latch seq 24; latched buy refused; seat grant refused (approvals_are_human_only); seat clear refused (clear_is_human_only); human clear seq 26 consumed the one-time approval; reuse refused | MET |
| Drill 4: stale-mark replay (window-1 blind_flatten intervals) → StaleExit, zero fills on stale marks | results.json d4: window-1 close seqs 2760 and 2812 replayed at mark age 3600 s → stale_exit, priced=false for both; 0 paper fills on those mints; fresh-mark control priced. Ledger also carries feed_degraded/no_new_positions (stale_mark) for both mints | MET |
| Drill 5: bot killed mid-position reconciles before its next intent | results.json d5: fill seq 20 → bot killed → bot_reconciled seq 21 → next fill seq 23; pre-kill position preserved in the fold | MET |
| Drill 6: corrupt feed degrades to NoNewPositions | results.json d6: corrupt (zero) price → {:degraded, :corrupt_price}; buy refused {:no_new_positions}; feed_degraded + no_new_positions ledger events | MET |
| Zero live-path proof: build check output + config audit attached | no-live-path.txt (mix test test/no_live_path_test.exs: 2 tests, 0 failures on the final tree); config-audit.txt + config-audit-summary.txt (only hit is the manifest's own no-wallet declaration; endpoints are the two public read-only feeds) | MET |
| CI: every PR merged on all-green CI except the commission's named skipped Ultrathink Muse Review check | W2–W4 landing records (coordinator-verified per PR); PR #336 checks at open: gates PASS, security suite PASS, Rust workspace + check pending at last read, Ultrathink Muse Review FAIL = the named skipped check | MET for W2–W4; PENDING for #336/#337 at close-out |
| "16% APY" hypothesis reported as a measured paper figure or as not measured (§8) | The bounded run produced 5 paper fills and no priced realised closes through the fleet (the one position_closed event carries no proceeds), so no paper return figure exists | NOT MEASURED (never a promise or a live capability) |

## Summary

- MET: 20 rows. PARTIALLY MET: 1 (W5 Port-adapter run — proven on the fixed
  tree, PR #336 awaiting merge). UNMET: 2 (a second real promotion dataset —
  R-7, promotion frozen by design; the cross-language promotion-rule
  differential harness — never built). NOT MEASURED: the 16% APY hypothesis.
  PENDING: CI completion on the two W5 PRs at the moment of writing.
- §6 safety register: unchanged by every wave; no safety value was altered
  for any drill (drills injected losses, marks and events only).

## Sufficiency verdict — re-issued (W5, against observed W2–W5 evidence)

W1's verdict was SUFFICIENT WITH GAPS. Re-issued verdict: **SUFFICIENT WITH
GAPS** — the shape was built and proven end to end in paper mode; the gaps
that remain are evidence gaps, not build gaps.

Closed since W1:

- Rattle Bazel std build (W1 gap c-1): closed by the W3 entry gate
  (bazel build //gsd 65/65, parity 15/15).
- Recorder / second-dataset seed (R-7 mechanism): the pd-feed recorder seals
  deterministic datasets (session-2027-01-02; the W5 live window dataset).
- Port engine adapter gap (recorded open at W4): closed by the W5 run on the
  fixed tree — the run found the two defects (PR #336) that the Stub-only
  test suite could not see, which is what the workflow proof was for.

Still open:

- Window-2 final ledger (snapshot 921): never located. Only window-1
  qualifies as a real independent dataset; the W5 live window (21 events)
  does not qualify either, so real promotion remains frozen under the
  two-dataset rule (R-7 stands).
- pump.fun REST HTTP 530 (R-6): the adapter remains an optional stub that
  performs no network call; pricing never depended on it. Not re-probed as a
  dependency in W5 — the live window used Portal WS + Solana RPC.
- Cross-language promotion-rule differential harness: never built (W4
  recorded); the Rust judge and the Elixir orchestration rule are pinned by
  version and fixture shapes only.
- PR #336 (Port-adapter fix) and this PR: opened, not merged at close-out;
  canonical reconcile is owed by the coordinator after merge.
