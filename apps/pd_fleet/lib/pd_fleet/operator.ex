defmodule PdFleet.Operator do
  @moduledoc """
  The operator surface: the entry points a human operator uses.

  The fleet is operator-started. There is no watcher, no auto-start
  unit with restart semantics, and no external resurrector in this
  application (PRD section 5, risk R-3). Starting the application,
  starting and stopping bots, latching and clearing the kill switch,
  and reading fleet status all happen through here or through the
  modules this module delegates to.
  """

  @spec start_fleet() :: {:ok, pid()} | {:error, term()}
  def start_fleet do
    Application.ensure_all_started(:pd_fleet)
  end

  @spec stop_fleet() :: :ok
  def stop_fleet do
    Application.stop(:pd_fleet)
  end

  @spec start_bot(term(), binary()) :: {:ok, pid()} | {:error, term()}
  def start_bot(bot_id, strategy_id),
    do: PdFleet.BotSupervisor.start_bot(bot_id, strategy_id)

  @spec latch_kill_switch(binary(), binary()) :: {:ok, map()} | {:error, term()}
  def latch_kill_switch(reason, by), do: PdFleet.KillSwitch.latch(reason, by)

  @spec clear_kill_switch(binary(), binary()) :: {:ok, map()} | {:error, term()}
  def clear_kill_switch(approval_id, by),
    do: PdFleet.KillSwitch.clear(approval_id, by)

  @spec status() :: map()
  def status do
    %{
      kill_switch_latched: PdFleet.KillSwitch.latched?(),
      suspended_bots: PdFleet.BotSupervisor.suspended(),
      bots:
        Enum.map(PdFleet.BotSupervisor.bots(), fn bot_id ->
          PdFleet.Bot.status(bot_id)
        end)
    }
  end
end
