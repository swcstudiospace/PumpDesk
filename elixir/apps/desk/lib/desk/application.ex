defmodule Desk.Application do
  @moduledoc """
  The desk's supervision tree. Seats, feeds and the event bus join it in phase 4.
  """

  use Application

  @impl true
  def start(_type, _args) do
    children = [
      %{id: :pumpdesk_halt_latch, start: {:pumpdesk_halt_latch, :start_link, []}}
    ]

    Supervisor.start_link(children, strategy: :one_for_one, name: Desk.Supervisor)
  end
end
