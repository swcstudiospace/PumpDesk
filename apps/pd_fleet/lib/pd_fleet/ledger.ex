defmodule PdFleet.Ledger do
  @moduledoc """
  Append-only in-session ledger for the fleet.

  Events are the evidence trail the PRD asks for: bot lifecycle,
  reconciliations, order intents, paper fills, halts, kill-switch
  transitions and (from U4.3) learning-loop transitions are appended
  here with a monotonic sequence number. State is a fold of events;
  `positions_for/1` is the fold bots reconcile against after a restart.

  When `:ledger_path` is configured, events are also appended as
  JSON lines to that path and reloaded at init, so the fold (and the
  kill-switch latch folded from it) survives an application or node
  restart. Without a path the ledger is session-local. Events are
  never rewritten or deleted by this module.
  """
  use GenServer

  # Client API

  def start_link(opts \\ []) do
    GenServer.start_link(__MODULE__, opts, name: __MODULE__)
  end

  @spec append(atom(), map()) :: map()
  def append(type, payload) when is_atom(type) and is_map(payload) do
    GenServer.call(__MODULE__, {:append, type, payload})
  end

  @spec events() :: [map()]
  def events, do: GenServer.call(__MODULE__, :events)

  @spec events_for(term()) :: [map()]
  def events_for(bot_id), do: GenServer.call(__MODULE__, {:events_for, bot_id})

  @spec positions_for(term()) :: map()
  def positions_for(bot_id) do
    bot_id
    |> events_for()
    |> fold_positions()
  end

  @doc "Fold PaperFill / PositionClosed events into open paper positions."
  @spec fold_positions([map()]) :: map()
  def fold_positions(events) do
    Enum.reduce(events, %{}, fn event, acc ->
      case event.type do
        :paper_fill ->
          mint = event.payload.mint

          Map.update(
            acc,
            mint,
            %{
              units: event.payload.units,
              cost_lamports: event.payload.size_lamports,
              strategy_id: event.payload.strategy_id
            },
            fn pos ->
              %{
                pos
                | units: pos.units + event.payload.units,
                  cost_lamports: pos.cost_lamports + event.payload.size_lamports
              }
            end
          )

        :position_closed ->
          Map.delete(acc, event.payload.mint)

        _ ->
          acc
      end
    end)
  end

  # Server

  @impl true
  def init(_opts) do
    path = Application.get_env(:pd_fleet, :ledger_path)
    events = load_events(path)
    seq = events |> Enum.map(& &1.seq) |> Enum.max(fn -> 0 end)
    {:ok, %{seq: seq, events: events, path: path}}
  end

  @impl true
  def handle_call({:append, type, payload}, _from, state) do
    seq = state.seq + 1

    event = %{
      seq: seq,
      type: type,
      payload: payload,
      bot_id: Map.get(payload, :bot_id),
      ts_epoch_s: Map.get(payload, :ts_epoch_s, System.os_time(:second))
    }

    persist(state.path, event)
    {:reply, event, %{state | seq: seq, events: state.events ++ [event]}}
  end

  defp persist(nil, _event), do: :ok

  defp persist(path, event) do
    line =
      PdFleet.Json.encode(%{
        "seq" => event.seq,
        "type" => Atom.to_string(event.type),
        "bot_id" => event.bot_id,
        "ts_epoch_s" => event.ts_epoch_s,
        "payload" => stringify(event.payload)
      })

    File.write!(path, line <> "\n", [:append])
  end

  defp load_events(nil), do: []

  defp load_events(path) do
    case File.read(path) do
      {:ok, contents} ->
        contents
        |> String.split("\n", trim: true)
        |> Enum.map(fn line ->
          {:ok, decoded} = PdFleet.Json.decode(line)

          %{
            seq: decoded["seq"],
            type: String.to_existing_atom(decoded["type"]),
            bot_id: decoded["bot_id"],
            ts_epoch_s: decoded["ts_epoch_s"],
            payload: atomise(decoded["payload"] || %{})
          }
        end)

      {:error, _} ->
        []
    end
  end

  defp stringify(map) when is_map(map) do
    Map.new(map, fn {k, v} -> {to_string(k), stringify_value(v)} end)
  end

  defp stringify_value(v) when is_map(v), do: stringify(v)

  defp stringify_value(v) when is_atom(v) and not is_nil(v) and not is_boolean(v),
    do: Atom.to_string(v)

  defp stringify_value(v), do: v

  defp atomise(map) do
    Map.new(map, fn {k, v} ->
      {String.to_atom(k), if(is_map(v), do: atomise(v), else: v)}
    end)
  end

  def handle_call(:events, _from, state), do: {:reply, state.events, state}

  def handle_call({:events_for, bot_id}, _from, state) do
    {:reply, Enum.filter(state.events, &(&1.bot_id == bot_id)), state}
  end
end
