defmodule PdFleet do
  @moduledoc """
  PumpDesk paper bot fleet (Elixir/OTP).

  Bots are strategy executors over the frozen pd-core interface: a
  bot emits order intents, and only pd-core (via the pd-engine line
  protocol) can turn an intent into a paper fill. Bots hold no
  credentials of any kind. The application is paper-only by
  construction; see docs in this app and the operator guide for the
  kill switch, reconcile-before-action and degradation behaviour.
  """
end
