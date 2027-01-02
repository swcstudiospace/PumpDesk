defmodule PdFleet.Bot do
  @moduledoc """
  One strategy executor bot.

  A bot emits order intents and nothing else. It holds no credentials.
  An intent becomes a paper fill only when the engine (pd-core over
  the line protocol) sizes it; the bot records the engine reply as a
  PaperFill ledger event.

  Reconcile-before-action: a bot starts in :reconciling. It folds the
  ledger, rebuilds its paper positions, asks the engine to evaluate
  halts, and only then moves to :ready. A bot whose reconciliation
  fails, or whose halt verdict is a halt, stays :inert and reports
  the reason; it emits no intent in either state.
  """
  use GenServer

  defstruct bot_id: nil,
            strategy_id: nil,
            status: :reconciling,
            inert_reason: nil,
            positions: %{},
            trades_today: 0

  # Client API

  def start_link(opts) do
    bot_id = Keyword.fetch!(opts, :bot_id)

    GenServer.start_link(__MODULE__, opts, name: {:via, Registry, {PdFleet.BotRegistry, bot_id}})
  end

  def child_spec(opts) do
    %{
      id: {__MODULE__, Keyword.fetch!(opts, :bot_id)},
      start: {__MODULE__, :start_link, [opts]},
      restart: :temporary
    }
  end

  @spec whereis(term()) :: pid() | nil
  def whereis(bot_id) do
    case Registry.lookup(PdFleet.BotRegistry, bot_id) do
      [{pid, _}] -> pid
      [] -> nil
    end
  end

  @spec status(term()) :: map()
  def status(bot_id) do
    case whereis(bot_id) do
      nil -> %{bot_id: bot_id, status: :not_running}
      pid -> GenServer.call(pid, :status)
    end
  end

  @spec emit_intent(term(), map()) :: {:ok, map()} | {:error, term()}
  def emit_intent(bot_id, intent) do
    case whereis(bot_id) do
      nil -> {:error, :not_running}
      pid -> GenServer.call(pid, {:emit_intent, intent})
    end
  end

  @spec reconcile(term()) :: {:ok, map()} | {:error, term()}
  def reconcile(bot_id) do
    case whereis(bot_id) do
      nil -> {:error, :not_running}
      pid -> GenServer.call(pid, :reconcile)
    end
  end

  # Server

  @impl true
  def init(opts) do
    state = %__MODULE__{
      bot_id: Keyword.fetch!(opts, :bot_id),
      strategy_id: Keyword.fetch!(opts, :strategy_id)
    }

    {:ok, state, {:continue, :reconcile}}
  end

  @impl true
  def handle_continue(:reconcile, state) do
    {:noreply, do_reconcile(state)}
  end

  @impl true
  def handle_call(:status, _from, state) do
    reply = %{
      bot_id: state.bot_id,
      strategy_id: state.strategy_id,
      status: state.status,
      inert_reason: state.inert_reason,
      positions: state.positions,
      trades_today: state.trades_today
    }

    {:reply, reply, state}
  end

  def handle_call(:reconcile, _from, state) do
    state = do_reconcile(state)
    {:reply, {:ok, status_map(state)}, state}
  end

  def handle_call({:emit_intent, _intent}, _from, %{status: :reconciling} = state) do
    {:reply, {:error, :reconciling}, state}
  end

  def handle_call({:emit_intent, _intent}, _from, %{status: :inert} = state) do
    {:reply, {:error, {:inert, state.inert_reason}}, state}
  end

  def handle_call({:emit_intent, intent}, _from, %{status: :ready} = state) do
    cond do
      PdFleet.KillSwitch.latched?() ->
        {:reply, {:error, :kill_switch_latched}, state}

      true ->
        case check_feed(intent) do
          :ok -> do_emit(state, intent)
          {:error, _} = err -> {:reply, err, state}
        end
    end
  end

  # Feed gate: U4.2 replaces the pass-through with the degradation
  # surface. Buys into a degraded instrument are refused; position
  # management (sells) is decided by PdFleet.FeedHealth.may_open?/1
  # callers through intent side, kept here as a single seam.
  defp check_feed(intent) do
    if Code.ensure_loaded?(PdFleet.FeedHealth) and
         function_exported?(PdFleet.FeedHealth, :may_open?, 1) do
      side = Map.get(intent, :side, "buy")

      if side == "buy" and not PdFleet.FeedHealth.may_open?(intent.mint) do
        {:error, {:no_new_positions, intent.mint}}
      else
        :ok
      end
    else
      :ok
    end
  end

  defp do_emit(state, intent) do
    equity = Application.get_env(:pd_fleet, :equity_lamports, 1_000_000_000)

    PdFleet.Ledger.append(:order_intent, %{
      bot_id: state.bot_id,
      strategy_id: state.strategy_id,
      mint: intent.mint,
      side: Map.get(intent, :side, "buy"),
      units: Map.get(intent, :units, 0)
    })

    if Map.get(intent, :side, "buy") == "sell" do
      event =
        PdFleet.Ledger.append(:position_closed, %{
          bot_id: state.bot_id,
          mint: intent.mint,
          reason: "intent_sell"
        })

      positions = PdFleet.Ledger.positions_for(state.bot_id)
      {:reply, {:ok, event}, %{state | positions: positions}}
    else
      facts = %{
        "score" => "1",
        "mint_exposure_lamports" =>
          state.positions
          |> Map.get(intent.mint, %{cost_lamports: 0})
          |> Map.fetch!(:cost_lamports),
        "open_positions" => map_size(state.positions),
        "trades_today" => state.trades_today,
        "liquidity_lamports" => Map.get(intent, :liquidity_lamports, equity),
        "remaining_daily_loss_budget_lamports" => equity,
        "already_open" => Map.has_key?(state.positions, intent.mint)
      }

      case PdFleet.Engine.size_position(equity, facts) do
        {:ok, %{"outcome" => "sized", "size_lamports" => size}} ->
          event =
            PdFleet.Ledger.append(:paper_fill, %{
              bot_id: state.bot_id,
              strategy_id: state.strategy_id,
              mint: intent.mint,
              units: Map.get(intent, :units, 0),
              size_lamports: size
            })

          positions = PdFleet.Ledger.positions_for(state.bot_id)

          {:reply, {:ok, event},
           %{state | positions: positions, trades_today: state.trades_today + 1}}

        {:ok, %{"outcome" => "rejected", "reject" => reject}} ->
          {:reply, {:error, {:engine_rejected, reject}}, state}

        {:error, _} = err ->
          {:reply, err, state}
      end
    end
  end

  defp do_reconcile(state) do
    positions = PdFleet.Ledger.positions_for(state.bot_id)
    equity = Application.get_env(:pd_fleet, :equity_lamports, 1_000_000_000)
    events = PdFleet.Ledger.events()
    inputs = PdFleet.Halts.inputs(events, %{equity_lamports: equity})

    case PdFleet.Engine.evaluate_halts(inputs, equity) do
      {:ok, %{"verdict" => "no_halt"}} ->
        PdFleet.Ledger.append(:bot_reconciled, %{
          bot_id: state.bot_id,
          open_positions: map_size(positions)
        })

        %{state | status: :ready, positions: positions, inert_reason: nil}

      {:ok, %{"verdict" => "halt", "reason" => reason}} ->
        PdFleet.Ledger.append(:bot_inert, %{
          bot_id: state.bot_id,
          reason: "halt:" <> reason
        })

        %{state | status: :inert, positions: positions, inert_reason: "halt:" <> reason}

      {:error, reason} ->
        PdFleet.Ledger.append(:bot_inert, %{
          bot_id: state.bot_id,
          reason: "reconcile_failed"
        })

        %{state | status: :inert, positions: positions, inert_reason: inspect(reason)}
    end
  end

  defp status_map(state) do
    %{bot_id: state.bot_id, status: state.status, positions: state.positions}
  end
end
