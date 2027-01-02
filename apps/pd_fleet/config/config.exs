import Config

# The fleet is paper-only. The engine adapter defaults to the in-process
# stub in tests; a deployment sets :engine_command to the pd-engine
# binary path so bots drive the pd-core line protocol (pd-core-iface/1).
config :pd_fleet,
  engine_adapter: PdFleet.Engine.Stub,
  engine_command: nil,
  equity_lamports: 1_000_000_000
