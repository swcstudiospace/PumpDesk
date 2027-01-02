defmodule PumpDesk.MixProject do
  use Mix.Project

  def project do
    [
      apps_path: "apps",
      version: "2.0.0-dev",
      start_permanent: Mix.env() == :prod,
      deps: deps(),
      releases: releases()
    ]
  end

  defp deps do
    [{:mix_audit, "~> 2.1", only: [:dev, :test], runtime: false}]
  end

  # The desk runs on a user's machine and the hub is hosted, so each has its
  # own release (ADR-0008).
  defp releases do
    [
      desk: [applications: [desk: :permanent]],
      hub: [applications: [hub: :permanent]]
    ]
  end
end
