defmodule HubWeb.Router do
  use Phoenix.Router, helpers: false

  import Phoenix.Controller
  import Phoenix.LiveView.Router
  import Plug.Conn

  pipeline :tenant do
    plug :accepts, ["html"]
    plug HubWeb.Tenant
    plug :fetch_session
    plug :put_root_layout, html: {HubWeb.Layouts, :root}
    plug :protect_from_forgery
    plug :put_secure_browser_headers, %{"content-security-policy" => "default-src 'self'"}
  end

  get "/healthz", HubWeb.HealthController, :show

  scope "/", HubWeb do
    pipe_through :tenant

    live_session :tenant, session: {HubWeb.Tenant, :live_session, []} do
      live "/", StatusLive
    end
  end
end
