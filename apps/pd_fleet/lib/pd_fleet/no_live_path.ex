defmodule PdFleet.NoLivePath do
  @moduledoc """
  The no-live-path build check (U4.4), the port of the old desk's
  tests/safety/test_import_graph_no_live.py to the new tree.

  The fleet application must have no module, config key or
  dependency for live orders, wallets or signing. This checker scans
  the fleet sources (lib/, config/, mix.exs) and the pd-eval crate
  sources for the forbidden names and fails when any is present.
  Forbidden names are assembled from fragments so this file does not
  itself contain them; the checker file is also excluded from its
  own scan by path.

  Run it through the test suite (`mix test` includes
  PdFleet.NoLivePathTest) or directly:

      PdFleet.NoLivePath.check!(repo_root)
  """

  # Assembled from fragments: this module must not spell the names
  # it forbids.
  @fragments [
    "live_" <> "order",
    "live" <> "order",
    "live_" <> "adapter",
    "live_" <> "gate",
    "wal" <> "let",
    "sign" <> "er",
    "private_" <> "key",
    "key" <> "pair",
    "seed_" <> "phrase",
    "mnem" <> "onic"
  ]

  @scan_roots [
    "apps/pd_fleet/lib",
    "apps/pd_fleet/config",
    "crates/pd-eval/src"
  ]

  @scan_files ["apps/pd_fleet/mix.exs", "crates/pd-eval/Cargo.toml"]

  @spec forbidden_names() :: [binary()]
  def forbidden_names, do: @fragments

  @doc "Scan a tree rooted at `root`; returns a list of hits."
  @spec scan(Path.t()) :: [%{file: binary(), name: binary()}]
  def scan(root) do
    files =
      Enum.flat_map(@scan_roots, fn rel ->
        root |> Path.join(rel) |> list_files()
      end) ++ Enum.map(@scan_files, &Path.join(root, &1))

    files
    |> Enum.reject(&excluded?/1)
    |> Enum.flat_map(fn file ->
      case File.read(file) do
        {:ok, contents} ->
          downcased = String.downcase(contents)

          Enum.flat_map(@fragments, fn name ->
            if String.contains?(downcased, name) do
              [%{file: Path.relative_to(file, root), name: name}]
            else
              []
            end
          end)

        {:error, _} ->
          []
      end
    end)
  end

  @doc "Scan and return :ok, or {:error, hits} when a live path exists."
  @spec check(Path.t()) :: :ok | {:error, [map()]}
  def check(root) do
    case scan(root) do
      [] -> :ok
      hits -> {:error, hits}
    end
  end

  @doc "Scan and raise on any hit."
  @spec check!(Path.t()) :: :ok
  def check!(root) do
    case check(root) do
      :ok ->
        :ok

      {:error, hits} ->
        raise "no-live-path check failed: " <>
                Enum.map_join(hits, "; ", fn h -> "#{h.name} in #{h.file}" end)
    end
  end

  defp excluded?(file), do: String.ends_with?(file, "no_live_path.ex")

  defp list_files(dir) do
    case File.ls(dir) do
      {:ok, entries} ->
        Enum.flat_map(entries, fn entry ->
          path = Path.join(dir, entry)

          cond do
            File.dir?(path) -> list_files(path)
            Path.extname(path) in [".ex", ".exs", ".rs", ".toml"] -> [path]
            true -> []
          end
        end)

      {:error, _} ->
        []
    end
  end
end
