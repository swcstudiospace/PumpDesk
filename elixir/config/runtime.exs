import Config

base_host = System.get_env("PUMPDESK_BASE_HOST", "desk.localhost")
port = String.to_integer(System.get_env("PUMPDESK_HUB_PORT", "4700"))

# Production reads the secret from the environment. Development and tests make a
# new one on every start, so none is ever committed.
secret_key_base =
  if config_env() == :prod do
    System.fetch_env!("SECRET_KEY_BASE")
  else
    Base.encode64(:crypto.strong_rand_bytes(48))
  end

config :hub, base_host: base_host

config :hub, HubWeb.Endpoint,
  secret_key_base: secret_key_base,
  url: [host: base_host],
  check_origin: ["//*.#{base_host}"],
  http: [ip: {127, 0, 0, 1}, port: port],
  server: config_env() != :test
