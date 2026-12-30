import Config

config :phoenix, :json_library, JSON

# The salts are not secrets: they are combined with secret_key_base, which is
# never committed (config/runtime.exs).
config :hub, HubWeb.Endpoint,
  adapter: Bandit.PhoenixAdapter,
  render_errors: [formats: [html: HubWeb.ErrorHTML], layout: false],
  pubsub_server: Hub.PubSub,
  live_view: [signing_salt: "pumpdesk-hub-live"]

if config_env() == :test do
  config :logger, level: :warning
end
