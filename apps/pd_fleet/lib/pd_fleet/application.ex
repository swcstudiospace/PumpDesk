defmodule PdFleet.Application do
  @moduledoc """
  Fleet application tree.

  Started by the operator (see PdFleet.Operator). Nothing in this
  tree restarts the application itself: supervision restarts bots
  inside a running session only, under PdFleet.BotSupervisor's
  bounded policy.
  """
  use Application

  @impl true
  def start(_type, _args) do
    children =
      [
        {Registry, keys: :unique, name: PdFleet.BotRegistry},
        PdFleet.Ledger,
        PdFleet.KillSwitch
      ] ++ engine_child() ++ [PdFleet.FeedHealth, PdFleet.Loop, PdFleet.BotSupervisor]

    opts = [strategy: :one_for_one, name: PdFleet.Supervisor]
    Supervisor.start_link(children, opts)
  end

  defp engine_child do
    case Application.get_env(:pd_fleet, :engine_command) do
      nil -> []
      command -> [{PdFleet.Engine.Port, command}]
    end
  end
end
