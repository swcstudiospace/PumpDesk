defmodule Desk.HaltLatchTest do
  use ExUnit.Case, async: false

  @latch :pumpdesk_halt_latch

  setup do
    :ok = Supervisor.terminate_child(Desk.Supervisor, @latch)
    {:ok, _pid} = Supervisor.restart_child(Desk.Supervisor, @latch)
    :ok
  end

  test "starts halted" do
    assert @latch.status() == {:halted, [:not_loaded]}
  end

  test "records each halt reason once" do
    :ok = @latch.halt(:daily_loss)
    :ok = @latch.halt(:daily_loss)

    assert @latch.status() == {:halted, [:not_loaded, :daily_loss]}
  end

  test "comes back halted after a crash" do
    pid = Process.whereis(@latch)
    ref = Process.monitor(pid)
    Process.exit(pid, :kill)
    assert_receive {:DOWN, ^ref, :process, ^pid, :killed}

    assert {:halted, [:not_loaded]} = await_restart(pid).status()
  end

  defp await_restart(old_pid, attempts \\ 100) do
    case Process.whereis(@latch) do
      pid when is_pid(pid) and pid != old_pid ->
        @latch

      _other when attempts > 0 ->
        Process.sleep(10)
        await_restart(old_pid, attempts - 1)
    end
  end
end
