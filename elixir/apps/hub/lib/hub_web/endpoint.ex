defmodule HubWeb.Endpoint do
  use Phoenix.Endpoint, otp_app: :hub

  # No :domain, so the cookie is host-only and one user's subdomain never
  # receives another's session (P2-WEB-02).
  @session_options [
    store: :cookie,
    key: "_pumpdesk_hub",
    signing_salt: "pumpdesk-hub-session",
    same_site: "Strict",
    http_only: true
  ]

  socket "/live", Phoenix.LiveView.Socket,
    websocket: [connect_info: [session: @session_options]],
    longpoll: [connect_info: [session: @session_options]]

  # No asset bundler yet: the LiveView client ships inside the dependencies.
  plug Plug.Static,
    at: "/assets/phoenix",
    from: {:phoenix, "priv/static"},
    only: ~w(phoenix.min.js)

  plug Plug.Static,
    at: "/assets/phoenix_live_view",
    from: {:phoenix_live_view, "priv/static"},
    only: ~w(phoenix_live_view.min.js)

  plug Plug.Static, at: "/assets", from: :hub, only: ~w(app.js)

  plug Plug.RequestId
  plug Plug.Telemetry, event_prefix: [:phoenix, :endpoint]
  plug Plug.Parsers, parsers: [:urlencoded], pass: ["text/html"]
  plug Plug.Head
  plug Plug.Session, @session_options
  plug HubWeb.Router
end
