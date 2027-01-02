defmodule PdFleet.KillSwitchTest do
  use ExUnit.Case, async: false

  setup do
    restart_fresh(PdFleet.KillSwitch)
    restart_fresh(PdFleet.Ledger)
    restart_fresh(PdFleet.KillSwitch)

    PdFleet.BotSupervisor.stop_bot("ks-bot")
    {:ok, _} = PdFleet.BotSupervisor.start_bot("ks-bot", "legacy_screening")
    wait_until(fn -> PdFleet.Bot.status("ks-bot").status == :ready end)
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

  test "latch blocks intents fleet-wide; clear needs a one-time human approval" do
    assert {:ok, _} = PdFleet.Bot.emit_intent("ks-bot", %{mint: "A", units: 1, side: "buy"})

    {:ok, _} = PdFleet.KillSwitch.latch("operator stop", "operator-ove")
    assert PdFleet.KillSwitch.latched?()

    assert {:error, :kill_switch_latched} =
             PdFleet.Bot.emit_intent("ks-bot", %{mint: "B", units: 1, side: "buy"})

    # No approval recorded: refused.
    assert {:error, :approval_missing_or_consumed} =
             PdFleet.KillSwitch.clear("approval-nope", "operator-ove")

    # A seat may not clear, and may not grant the approval.
    {:ok, approval} = PdFleet.KillSwitch.grant_clear_approval("operator-ove")

    assert {:error, :approvals_are_human_only} =
             PdFleet.KillSwitch.grant_clear_approval("bot-02-risk")

    assert {:error, :clear_is_human_only} =
             PdFleet.KillSwitch.clear(approval, "bot-02-risk")

    # Human clear with the recorded approval works and consumes it.
    assert {:ok, cleared} = PdFleet.KillSwitch.clear(approval, "operator-ove")
    assert cleared.type == :kill_switch_cleared
    refute PdFleet.KillSwitch.latched?()

    # The same approval cannot clear a second latch.
    {:ok, _} = PdFleet.KillSwitch.latch("again", "operator-ove")

    assert {:error, :approval_missing_or_consumed} =
             PdFleet.KillSwitch.clear(approval, "operator-ove")
  end


  test "halt inputs carry a string halt_reason the real pd-engine accepts" do
    # Regression (W5 U5.1): PdFleet.Halts.inputs/2 sent halt_reason as
    # nil; the Stub tolerated it but the real pd-engine replies
    # invalid_params ("param halt_reason must be a string"), so every
    # bot reconciled inert under the Port adapter.
    inputs = PdFleet.Halts.inputs([], %{equity_lamports: 1_000_000_000})
    assert is_binary(inputs["halt_reason"])
    assert {:ok, _} = PdFleet.Json.decode(PdFleet.Json.encode(inputs))
  end

  test "daily-loss halt self-clears at UTC rollover; human halt persists" do
    yesterday =
      DateTime.utc_now()
      |> DateTime.add(-86_400, :second)

    events = [
      %{type: :daily_loss_halt, ts_epoch_s: DateTime.to_unix(yesterday), seq: 1, payload: %{}}
    ]

    refute PdFleet.Halts.daily_loss_halt_active?(events, DateTime.utc_now())

    today_events = [
      %{
        type: :daily_loss_halt,
        ts_epoch_s: DateTime.to_unix(DateTime.utc_now()),
        seq: 1,
        payload: %{}
      }
    ]

    assert PdFleet.Halts.daily_loss_halt_active?(today_events, DateTime.utc_now())

    human = [
      %{type: :human_halt, ts_epoch_s: DateTime.to_unix(yesterday), seq: 1, payload: %{}}
    ]

    assert PdFleet.Halts.human_halt_active?(human)

    cleared =
      human ++
        [
          %{
            type: :human_halt_cleared,
            ts_epoch_s: DateTime.to_unix(yesterday),
            seq: 2,
            payload: %{}
          }
        ]

    refute PdFleet.Halts.human_halt_active?(cleared)
  end
end
