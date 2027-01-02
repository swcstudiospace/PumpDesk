defmodule PdFleet.Halts do
  @moduledoc """
  Halt bookkeeping over the ledger fold (port of the old desk's
  semantics in risk/engine/steps.py and risk/killswitch.py):

    * a daily-loss halt self-clears at UTC rollover — it is active
      only on the UTC day it was recorded;
    * a human halt persists until a HumanHaltCleared event;
    * the kill-switch latch persists until a KillSwitchCleared event
      (see PdFleet.KillSwitch).
  """

  @spec daily_loss_halt_active?([map()], DateTime.t()) :: boolean()
  def daily_loss_halt_active?(events, now) do
    today = DateTime.to_date(now)

    events
    |> Enum.filter(&(&1.type == :daily_loss_halt))
    |> Enum.any?(fn event ->
      event_date =
        event.ts_epoch_s |> DateTime.from_unix!() |> DateTime.to_date()

      Date.compare(event_date, today) == :eq
    end)
  end

  @spec human_halt_active?([map()]) :: boolean()
  def human_halt_active?(events) do
    last_set =
      events
      |> Enum.filter(&(&1.type == :human_halt))
      |> List.last()

    last_clear =
      events
      |> Enum.filter(&(&1.type == :human_halt_cleared))
      |> List.last()

    last_set != nil and (last_clear == nil or last_clear.seq < last_set.seq)
  end

  @spec inputs([map()], map()) :: map()
  def inputs(events, opts \\ %{}) do
    now = Map.get(opts, :now, DateTime.utc_now())
    equity = Map.get(opts, :equity_lamports, 0)

    %{
      "kill_latched" => PdFleet.KillSwitch.latched?(),
      "halt_active" => human_halt_active?(events) or daily_loss_halt_active?(events, now),
      "halt_reason" => nil,
      "cleared_today" => false,
      "day_start_equity_lamports" => Map.get(opts, :day_start_equity_lamports, equity),
      "peak_equity_lamports" => Map.get(opts, :peak_equity_lamports, equity),
      "mtm_age_s" => Map.get(opts, :mtm_age_s, 0),
      "open_breakers" => Map.get(opts, :open_breakers, []),
      "mtm_interval_s" => 60
    }
  end
end
