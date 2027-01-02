defmodule PdFleet.BotSupervisor do
  @moduledoc """
  One supervision tree per bot, with bounded restart intensity.

  A DynamicSupervisor holds one child per bot id. This manager owns
  the restart policy: when a bot exits abnormally it is restarted,
  and the restarted bot reconciles before it may act (PdFleet.Bot).
  A bot that crashes 3 times inside 60 seconds is suspended: it is
  not restarted again, a BotSuspended ledger event records the
  suspension, and the operator surface flags it. There is no restart
  storm and no external resurrector — supervision exists only inside
  a running, operator-started session.
  """
  use GenServer

  @max_crashes 3
  @window_s 60

  def start_link(opts \\ []) do
    GenServer.start_link(__MODULE__, opts, name: __MODULE__)
  end

  @spec start_bot(term(), binary()) :: {:ok, pid()} | {:error, term()}
  def start_bot(bot_id, strategy_id) do
    GenServer.call(__MODULE__, {:start_bot, bot_id, strategy_id})
  end

  @spec stop_bot(term()) :: :ok | {:error, term()}
  def stop_bot(bot_id), do: GenServer.call(__MODULE__, {:stop_bot, bot_id})

  @spec suspended() :: [term()]
  def suspended, do: GenServer.call(__MODULE__, :suspended)

  @spec bots() :: [term()]
  def bots, do: GenServer.call(__MODULE__, :bots)

  # Server

  @impl true
  def init(_opts) do
    {:ok, dyn} = DynamicSupervisor.start_link(strategy: :one_for_one)

    {:ok, %{dyn: dyn, crashes: %{}, suspended: MapSet.new(), strategies: %{}, monitors: %{}}}
  end

  @impl true
  def handle_call({:start_bot, bot_id, strategy_id}, _from, state) do
    if MapSet.member?(state.suspended, bot_id) do
      {:reply, {:error, :suspended}, state}
    else
      case start_child(state.dyn, bot_id, strategy_id) do
        {:ok, pid} ->
          ref = Process.monitor(pid)

          {:reply, {:ok, pid},
           %{
             state
             | strategies: Map.put(state.strategies, bot_id, strategy_id),
               monitors: Map.put(state.monitors, ref, bot_id)
           }}

        other ->
          {:reply, other, state}
      end
    end
  end

  def handle_call({:stop_bot, bot_id}, _from, state) do
    case PdFleet.Bot.whereis(bot_id) do
      nil ->
        {:reply, {:error, :not_running}, state}

      pid ->
        DynamicSupervisor.terminate_child(state.dyn, pid)
        {:reply, :ok, state}
    end
  end

  def handle_call(:suspended, _from, state),
    do: {:reply, MapSet.to_list(state.suspended), state}

  def handle_call(:bots, _from, state),
    do: {:reply, Map.keys(state.strategies), state}

  @impl true
  def handle_info({:DOWN, ref, :process, _pid, reason}, state) do
    {bot_id, monitors} = Map.pop(state.monitors, ref)
    state = %{state | monitors: monitors}

    cond do
      bot_id == nil ->
        {:noreply, state}

      reason in [:normal, :shutdown] or match?({:shutdown, _}, reason) ->
        {:noreply, %{state | strategies: Map.delete(state.strategies, bot_id)}}

      true ->
        now = System.monotonic_time(:second)

        recent =
          state.crashes
          |> Map.get(bot_id, [])
          |> Enum.filter(&(now - &1 < @window_s))

        crashes = recent ++ [now]
        state = %{state | crashes: Map.put(state.crashes, bot_id, crashes)}

        if length(crashes) >= @max_crashes do
          PdFleet.Ledger.append(:bot_suspended, %{
            bot_id: bot_id,
            reason: "crash_loop",
            crashes_in_window: length(crashes)
          })

          {:noreply,
           %{
             state
             | suspended: MapSet.put(state.suspended, bot_id),
               strategies: Map.delete(state.strategies, bot_id)
           }}
        else
          state =
            case start_child(state.dyn, bot_id, state.strategies[bot_id]) do
              {:ok, pid} ->
                ref = Process.monitor(pid)
                %{state | monitors: Map.put(state.monitors, ref, bot_id)}

              _ ->
                state
            end

          {:noreply, state}
        end
    end
  end

  defp start_child(dyn, bot_id, strategy_id) do
    DynamicSupervisor.start_child(
      dyn,
      {PdFleet.Bot, [bot_id: bot_id, strategy_id: strategy_id]}
    )
  end
end
