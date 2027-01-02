defmodule Hub.Application do
  @moduledoc "The hosted service's supervision tree."

  use Application

  @impl true
  def start(_type, _args) do
    children = [
      {Phoenix.PubSub, name: Hub.PubSub},
      HubWeb.Endpoint
    ]

    Supervisor.start_link(children, strategy: :one_for_one, name: Hub.Supervisor)
  end

  @impl true
  def config_change(changed, _new, removed) do
    HubWeb.Endpoint.config_change(changed, removed)
    :ok
  end
end
