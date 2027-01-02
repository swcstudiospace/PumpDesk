defmodule PdFleet.FeedDegradationTest do
  use ExUnit.Case, async: false

  @now 1_798_884_152

  setup do
    for bot_id <- PdFleet.BotSupervisor.bots() do
      PdFleet.BotSupervisor.stop_bot(bot_id)
    end

    restart_fresh(PdFleet.KillSwitch)
    restart_fresh(PdFleet.Ledger)
    restart_fresh(PdFleet.KillSwitch)
    restart_fresh(PdFleet.FeedHealth)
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

  defp mark(mint, price, ts, source \\ "portal") do
    %{mint: mint, price: price, ts_epoch_s: ts, source: source}
  end

  test "corrupt-feed drill: stale and corrupt marks degrade to NoNewPositions with ledger evidence" do
    {:ok, _} = PdFleet.BotSupervisor.start_bot("feed-bot", "legacy_screening")
    wait_until(fn -> PdFleet.Bot.status("feed-bot").status == :ready end)

    # Fresh mark: trading open.
    assert :ok = PdFleet.FeedHealth.ingest(mark("MINTF", 100, @now), @now)
    assert PdFleet.FeedHealth.may_open?("MINTF")
    assert {:ok, _} = PdFleet.Bot.emit_intent("feed-bot", %{mint: "MINTF", units: 5, side: "buy"})

    # Corrupt mark (non-positive price): degradation.
    assert {:degraded, :corrupt_price} =
             PdFleet.FeedHealth.ingest(mark("MINTF", 0, @now), @now)

    refute PdFleet.FeedHealth.may_open?("MINTF")

    assert Enum.any?(
             PdFleet.Ledger.events(),
             &(&1.type == :feed_degraded and &1.payload.mint == "MINTF")
           )

    assert Enum.any?(
             PdFleet.Ledger.events(),
             &(&1.type == :no_new_positions and &1.payload.mint == "MINTF")
           )

    # New positions refused; the open position can still be closed.
    assert {:error, {:no_new_positions, "MINTF"}} =
             PdFleet.Bot.emit_intent("feed-bot", %{mint: "MINTF", units: 5, side: "buy"})

    assert {:ok, _} =
             PdFleet.Bot.emit_intent("feed-bot", %{mint: "MINTF", units: 5, side: "sell"})

    # The operator surface shows the degradation.
    surface = PdFleet.OperatorSurface.status()
    assert Enum.any?(surface.no_new_positions, &(&1.mint == "MINTF"))

    # A fresh, consistent mark recovers the mint.
    assert :ok = PdFleet.FeedHealth.ingest(mark("MINTF", 101, @now), @now)
    assert PdFleet.FeedHealth.may_open?("MINTF")
  end

  test "stale marks, misses and contradictory sources each degrade" do
    assert {:degraded, :stale_mark} =
             PdFleet.FeedHealth.ingest(mark("OLD", 10, @now - 121), @now)

    assert :ok = PdFleet.FeedHealth.miss("MISSY")
    assert :ok = PdFleet.FeedHealth.miss("MISSY")
    assert {:degraded, :data_stale_misses} = PdFleet.FeedHealth.miss("MISSY")

    assert :ok = PdFleet.FeedHealth.ingest(mark("CONTRA", 100, @now, "portal"), @now)

    assert {:degraded, :contradictory} =
             PdFleet.FeedHealth.ingest(mark("CONTRA", 120, @now, "rpc"), @now)

    degraded = PdFleet.FeedHealth.degraded()
    assert degraded["OLD"] == :stale_mark
    assert degraded["MISSY"] == :data_stale_misses
    assert degraded["CONTRA"] == :contradictory
  end
end
