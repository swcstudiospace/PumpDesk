defmodule HubWeb.Tenant do
  @moduledoc """
  Picks the account from the request's subdomain (P2-WEB-01). Only one label
  directly under the base host names an account; everything else is refused.
  """

  @behaviour Plug

  import Plug.Conn

  @name ~r/\A[a-z0-9](?:[a-z0-9-]{1,30}[a-z0-9])?\z/
  @reserved ~w(admin api app www)

  @impl true
  def init(opts), do: opts

  @impl true
  def call(conn, _opts) do
    case from_host(conn.host, Application.fetch_env!(:hub, :base_host)) do
      {:ok, tenant} -> assign(conn, :tenant, tenant)
      :error -> conn |> send_resp(404, "Not Found") |> halt()
    end
  end

  @doc "The session a LiveView receives for the request's account."
  def live_session(conn), do: %{"tenant" => conn.assigns.tenant}

  @doc "The account a host names, or `:error`."
  @spec from_host(String.t(), String.t()) :: {:ok, String.t()} | :error
  def from_host(host, base_host) do
    host = String.downcase(host)
    suffix = "." <> String.downcase(base_host)

    with true <- String.ends_with?(host, suffix),
         name = binary_part(host, 0, byte_size(host) - byte_size(suffix)),
         true <- Regex.match?(@name, name) and name not in @reserved do
      {:ok, name}
    else
      _other -> :error
    end
  end
end
