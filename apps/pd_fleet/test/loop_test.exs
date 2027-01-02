defmodule PdFleet.LoopTest do
  use ExUnit.Case, async: false

  setup do
    Application.put_env(:pd_fleet, :loop, %{
      min_dwell_ms: 0,
      max_concurrent_evaluations: 2,
      max_promotions_per_period: 3,
      period_ms: 86_400_000,
      retire_spike_threshold: 3,
      retire_spike_window_ms: 3_600_000
    })

    restart_fresh(PdFleet.Loop)
    restart_fresh(PdFleet.KillSwitch)
    restart_fresh(PdFleet.Ledger)
    restart_fresh(PdFleet.KillSwitch)
    :ok
  end

  defp restart_fresh(name) do
    if Process.whereis(name) do
      Supervisor.terminate_child(PdFleet.Supervisor, name)
      Supervisor.restart_child(PdFleet.Supervisor, name)
    end

    wait_until(fn -> Process.whereis(name) != nil end)
  end

  defp wait_until(fun, attempts \\ 100)
  defp wait_until(_fun, 0), do: raise("condition not met in time")

  defp wait_until(fun, attempts) do
    if fun.(),
      do: :ok,
      else:
        (
          Process.sleep(20)
          wait_until(fun, attempts - 1)
        )
  end

  defp card(pnl, pf, dd, trades) do
    %{
      net_pnl_lamports: pnl,
      profit_factor: pf,
      max_drawdown: dd,
      worst_window_drawdown: dd,
      closed_trades: trades
    }
  end

  defp winning(ds) do
    %{dataset_id: ds, clean: card(2_000, 1.5, 0.10, 80), degraded: card(1_200, 1.3, 0.12, 70)}
  end

  defp incumbent(ds) do
    %{dataset_id: ds, clean: card(1_000, 1.4, 0.10, 90), degraded: card(800, 1.3, 0.11, 85)}
  end

  defp submit(id) do
    {:ok, candidate} =
      PdFleet.Loop.submit_candidate(id, "momentum_breakout", %{breakout_bps: 100}, ["gen-a"])

    candidate
  end

  test "promotion refused on one dataset, and the candidate retires" do
    candidate = submit("c-one")
    assert candidate.state == :evaluating

    {:ok, retired} =
      PdFleet.Loop.record_evaluation("c-one", [winning("ds-1")], [incumbent("ds-1")])

    assert retired.state == :retired

    assert Enum.any?(
             PdFleet.Ledger.events(),
             &(&1.type == :candidate_transition and &1.payload.to == "retired")
           )
  end

  test "promotion refused on overlapping generation and promotion datasets" do
    submit("c-overlap")

    {:ok, retired} =
      PdFleet.Loop.record_evaluation(
        "c-overlap",
        [winning("gen-a"), winning("ds-2")],
        [incumbent("gen-a"), incumbent("ds-2")]
      )

    assert retired.state == :retired
  end

  test "promotion granted on two independent wins, with evidence recorded" do
    submit("c-win")

    {:ok, deployed} =
      PdFleet.Loop.record_evaluation(
        "c-win",
        [winning("ds-1"), winning("ds-2")],
        [incumbent("ds-1"), incumbent("ds-2")]
      )

    assert deployed.state == :paper_deployed

    transition =
      Enum.find(
        PdFleet.Ledger.events(),
        &(&1.type == :candidate_transition and &1.payload.to == "paper_deployed")
      )

    assert transition.payload.dataset_ids == ["ds-1", "ds-2"]
    assert transition.payload.rule_version == "promotion-rule/1"
    assert is_binary(transition.payload.scorecard_hash)
  end

  test "hostile evaluation: clean win with a failing degraded run does not promote" do
    submit("c-hostile")

    degraded_failure = %{
      dataset_id: "ds-2",
      clean: card(2_000, 1.5, 0.10, 80),
      degraded: card(1_500, 1.05, 0.12, 70)
    }

    {:ok, retired} =
      PdFleet.Loop.record_evaluation(
        "c-hostile",
        [winning("ds-1"), degraded_failure],
        [incumbent("ds-1"), incumbent("ds-2")]
      )

    assert retired.state == :retired
  end

  test "a definition reaching for a safety parameter is refused at submission" do
    assert {:error, {:invalid_definition, _reason}} =
             PdFleet.Loop.submit_candidate(
               "c-reach",
               "momentum_breakout",
               %{"daily_loss_halt_fraction" => 1},
               ["gen-a"]
             )

    assert PdFleet.Loop.candidate("c-reach") == nil
  end

  test "evidence freeze blocks promotion but never a safety retirement" do
    submit("c-freeze")
    :ok = PdFleet.Loop.freeze_promotions(true)

    assert {:error, :promotions_frozen} =
             PdFleet.Loop.record_evaluation(
               "c-freeze",
               [winning("ds-1"), winning("ds-2")],
               [incumbent("ds-1"), incumbent("ds-2")]
             )

    assert {:ok, retired} = PdFleet.Loop.retire("c-freeze", "safety-parameter breach")
    assert retired.state == :retired
    :ok = PdFleet.Loop.freeze_promotions(false)
  end

  test "retirement spike pauses the loop and alerts the operator" do
    for id <- ["s-1", "s-2", "s-3"] do
      submit(id)
      {:ok, _} = PdFleet.Loop.retire(id, "operator retire")
    end

    assert PdFleet.Loop.loop_state().paused

    assert Enum.any?(PdFleet.Ledger.events(), &(&1.type == :loop_paused))
    assert Enum.any?(PdFleet.Ledger.events(), &(&1.type == :operator_alert))

    assert {:error, :loop_paused} =
             PdFleet.Loop.submit_candidate(
               "s-4",
               "momentum_breakout",
               %{breakout_bps: 1},
               ["gen-a"]
             )
  end
end
