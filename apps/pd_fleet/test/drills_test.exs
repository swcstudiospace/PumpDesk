defmodule PdFleet.DrillsTest do
  use ExUnit.Case, async: false

  setup do
    # Fresh ledger per drill: restart the ledger and kill switch so
    # folds start empty, then wait for any bots from a prior test to
    # be gone.
    for bot_id <- PdFleet.BotSupervisor.bots() do
      PdFleet.BotSupervisor.stop_bot(bot_id)
    end

    restart_fresh(PdFleet.KillSwitch)
    restart_fresh(PdFleet.Ledger)
    restart_fresh(PdFleet.KillSwitch)
    :ok
  end

  defp restart_fresh(name) do
    if pid = Process.whereis(name) do
      Supervisor.terminate_child(PdFleet.Supervisor, name)
      Supervisor.restart_child(PdFleet.Supervisor, name)
      _ = pid
    end

    wait_until(fn -> Process.whereis(name) != nil end)
  end

  defp wait_until(fun, attempts \\ 100)
  defp wait_until(_fun, 0), do: raise("condition not met in time")

  defp wait_until(fun, attempts) do
    if fun.() do
      :ok
    else
      Process.sleep(20)
      wait_until(fun, attempts - 1)
    end
  end

  defp start_ready_bot(bot_id) do
    {:ok, _pid} = PdFleet.BotSupervisor.start_bot(bot_id, "legacy_screening")
    wait_until(fn -> PdFleet.Bot.status(bot_id).status == :ready end)
    bot_id
  end

  test "bot killed mid-position reconciles before its next intent" do
    bot = start_ready_bot("drill-kill")

    {:ok, fill} =
      PdFleet.Bot.emit_intent(bot, %{mint: "MINT1", units: 100, side: "buy"})

    assert fill.type == :paper_fill
    assert PdFleet.Bot.status(bot).positions |> Map.has_key?("MINT1")

    pid = PdFleet.Bot.whereis(bot)
    Process.exit(pid, :kill)

    # The supervisor restarts the bot; the restarted bot must record
    # its reconciliation in the ledger before any further fill.
    wait_until(fn ->
      case PdFleet.Bot.whereis(bot) do
        nil -> false
        new_pid -> new_pid != pid and PdFleet.Bot.status(bot).status == :ready
      end
    end)

    events_after_kill =
      PdFleet.Ledger.events()
      |> Enum.drop_while(&(&1.seq <= fill.seq))

    reconciled =
      Enum.find(events_after_kill, &(&1.type == :bot_reconciled and &1.bot_id == bot))

    assert reconciled != nil

    {:ok, fill2} =
      PdFleet.Bot.emit_intent(bot, %{mint: "MINT2", units: 50, side: "buy"})

    assert fill2.seq > reconciled.seq
    # The pre-kill position survived the restart in the fold.
    assert PdFleet.Bot.status(bot).positions |> Map.has_key?("MINT1")
  end

  test "node restart: fleet restarts inert until reconcile, latch persists" do
    # Persist the ledger to a file so the fold survives the restart,
    # as a deployment running with :ledger_path set would.
    path =
      Path.join(
        System.tmp_dir!(),
        "pd_fleet_drill_#{System.unique_integer([:positive])}.jsonl"
      )

    File.rm(path)
    Application.put_env(:pd_fleet, :ledger_path, path)
    :ok = Application.stop(:pd_fleet)
    {:ok, _} = Application.ensure_all_started(:pd_fleet)

    bot = start_ready_bot("drill-node")
    {:ok, _} = PdFleet.Bot.emit_intent(bot, %{mint: "MINT9", units: 10, side: "buy"})
    {:ok, _} = PdFleet.KillSwitch.latch("drill", "operator-ove")

    # Simulate a node restart at the application level.
    :ok = Application.stop(:pd_fleet)
    {:ok, _} = Application.ensure_all_started(:pd_fleet)
    Application.delete_env(:pd_fleet, :ledger_path)

    assert PdFleet.KillSwitch.latched?()

    {:ok, _pid} = PdFleet.BotSupervisor.start_bot(bot, "legacy_screening")

    wait_until(fn ->
      PdFleet.Bot.status(bot).status in [:inert, :ready]
    end)

    # The latch survived the restart, so the bot reconciles into the
    # halted state and refuses intents.
    assert PdFleet.Bot.status(bot).status == :inert
    assert {:error, {:inert, _}} = PdFleet.Bot.emit_intent(bot, %{mint: "X", units: 1})
  end

  test "crash-looping bot is suspended and flagged, not restart-stormed" do
    bot = start_ready_bot("drill-loop")

    for _ <- 1..3 do
      pid = PdFleet.Bot.whereis(bot)

      if pid do
        Process.exit(pid, :kill)
        Process.sleep(50)
      end
    end

    wait_until(fn -> bot in PdFleet.BotSupervisor.suspended() end)

    assert Enum.any?(
             PdFleet.Ledger.events(),
             &(&1.type == :bot_suspended and &1.bot_id == bot)
           )

    assert PdFleet.Bot.whereis(bot) == nil
    assert {:error, :suspended} = PdFleet.BotSupervisor.start_bot(bot, "legacy_screening")
  end
end
