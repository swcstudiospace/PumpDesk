defmodule PdFleet.OperatorSurface do
  @moduledoc """
  The operator-visible fleet state: bots, kill-switch latch,
  suspensions, and the feed degradation surface (U4.2). A degraded
  mint appears here as a NoNewPositions entry naming the mint and
  the degradation reason, alongside the ledger events that recorded
  the transition.
  """

  @spec status() :: map()
  def status do
    feed = PdFleet.FeedHealth.status()

    %{
      kill_switch_latched: PdFleet.KillSwitch.latched?(),
      suspended_bots: PdFleet.BotSupervisor.suspended(),
      bots: Enum.map(PdFleet.BotSupervisor.bots(), &PdFleet.Bot.status/1),
      feed: feed,
      no_new_positions:
        Enum.map(feed.degraded, fn {mint, reason} ->
          %{mint: mint, reason: reason}
        end)
    }
  end
end
