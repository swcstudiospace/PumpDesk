defmodule HubWeb.StatusLive do
  @moduledoc "The account's front page. Desk state arrives in phase 5."

  use Phoenix.LiveView

  @impl true
  def mount(_params, %{"tenant" => tenant}, socket) do
    {:ok, assign(socket, :tenant, tenant)}
  end

  @impl true
  def render(assigns) do
    ~H"""
    <main>
      <h1>{@tenant}</h1>
      <p>No desk is paired with this account yet.</p>
    </main>
    """
  end
end
