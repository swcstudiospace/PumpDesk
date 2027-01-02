defmodule PdFleet.FeedHealth do
  @moduledoc """
  Feed handling and the degradation surface (U4.2).

  Semantics: the DataStale breaker parameters from pd-core (120 s
  silence, 3 misses) plus contradiction detection across sources.

  A mint is degraded when a mark for it is corrupt (non-positive
  price), stale (older than 120 s at ingest), contradicted by another
  source's recent mark (prices diverging by more than 5%), or its
  feed records 3 consecutive misses. Degradation is fleet-wide for
  the affected mint: `may_open?/1` returns false, bots refuse new
  positions in that mint, and existing positions keep being managed
  (sells and closes are not gated here). Every degradation and every
  recovery is a ledger event, and the degraded set is readable on the
  operator surface (PdFleet.OperatorSurface).

  The 5% contradiction band is a fleet-layer choice: the PRD names
  stale/contradictory feeds without pinning a band, and pd-core's
  mark rules govern individual marks rather than cross-source
  agreement. It is recorded here as the fleet's documented value.
  """
  use GenServer

  @stale_after_s 120
  @max_misses 3
  @contradiction_num 5
  @contradiction_den 100

  # Client API

  def start_link(opts \\ []) do
    GenServer.start_link(__MODULE__, opts, name: __MODULE__)
  end

  @spec ingest(map(), integer() | nil) :: :ok | {:degraded, atom()}
  def ingest(mark, now_epoch_s \\ nil) do
    GenServer.call(__MODULE__, {:ingest, mark, now_epoch_s || System.os_time(:second)})
  end

  @spec miss(binary()) :: :ok | {:degraded, atom()}
  def miss(mint), do: GenServer.call(__MODULE__, {:miss, mint})

  @spec may_open?(binary()) :: boolean()
  def may_open?(mint), do: GenServer.call(__MODULE__, {:may_open?, mint})

  @spec degraded() :: map()
  def degraded, do: GenServer.call(__MODULE__, :degraded)

  @spec status() :: map()
  def status, do: GenServer.call(__MODULE__, :status)

  # Server

  @impl true
  def init(_opts) do
    {:ok, %{marks: %{}, misses: %{}, degraded: %{}}}
  end

  @impl true
  def handle_call({:ingest, mark, now}, _from, state) do
    mint = mark.mint

    cond do
      not is_number(mark.price) or mark.price <= 0 ->
        {:reply, {:degraded, :corrupt_price}, degrade(state, mint, :corrupt_price)}

      now - mark.ts_epoch_s > @stale_after_s ->
        {:reply, {:degraded, :stale_mark}, degrade(state, mint, :stale_mark)}

      true ->
        marks =
          Map.update(
            state.marks,
            mint,
            %{mark.source => {mark.price, mark.ts_epoch_s}},
            fn by_source ->
              Map.put(by_source, mark.source, {mark.price, mark.ts_epoch_s})
            end
          )

        state = %{state | marks: marks, misses: Map.put(state.misses, mint, 0)}

        if contradictory?(Map.fetch!(marks, mint)) do
          {:reply, {:degraded, :contradictory}, degrade(state, mint, :contradictory)}
        else
          {:reply, :ok, maybe_recover(state, mint)}
        end
    end
  end

  def handle_call({:miss, mint}, _from, state) do
    misses = Map.get(state.misses, mint, 0) + 1
    state = %{state | misses: Map.put(state.misses, mint, misses)}

    if misses >= @max_misses do
      {:reply, {:degraded, :data_stale_misses}, degrade(state, mint, :data_stale_misses)}
    else
      {:reply, :ok, state}
    end
  end

  def handle_call({:may_open?, mint}, _from, state) do
    {:reply, not Map.has_key?(state.degraded, mint), state}
  end

  def handle_call(:degraded, _from, state), do: {:reply, state.degraded, state}

  def handle_call(:status, _from, state) do
    reply = %{
      degraded: state.degraded,
      misses: state.misses,
      instruments: Map.keys(state.marks)
    }

    {:reply, reply, state}
  end

  defp contradictory?(by_source) when map_size(by_source) < 2, do: false

  defp contradictory?(by_source) do
    prices = by_source |> Map.values() |> Enum.map(&elem(&1, 0))
    low = Enum.min(prices)
    high = Enum.max(prices)
    low > 0 and (high - low) * @contradiction_den > low * @contradiction_num
  end

  defp degrade(state, mint, reason) do
    if Map.has_key?(state.degraded, mint) do
      state
    else
      PdFleet.Ledger.append(:feed_degraded, %{mint: mint, reason: Atom.to_string(reason)})

      PdFleet.Ledger.append(:no_new_positions, %{mint: mint, reason: Atom.to_string(reason)})

      %{state | degraded: Map.put(state.degraded, mint, reason)}
    end
  end

  defp maybe_recover(state, mint) do
    if Map.has_key?(state.degraded, mint) do
      PdFleet.Ledger.append(:feed_recovered, %{mint: mint})
      %{state | degraded: Map.delete(state.degraded, mint)}
    else
      state
    end
  end
end
