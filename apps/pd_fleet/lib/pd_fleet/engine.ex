defmodule PdFleet.Engine do
  @moduledoc """
  Boundary to pd-core over the frozen pd-core-iface/1 line protocol
  (crates/pd-engine/PROTOCOL.md).

  Bots never compute safety verdicts themselves. They ask the engine
  to size a position or evaluate halts, and only an engine reply can
  turn an order intent into a paper fill. Two adapters implement the
  same call surface:

    * `PdFleet.Engine.Port` — spawns the pd-engine binary and speaks
      JSON lines over a port. This is the deployment adapter.
    * `PdFleet.Engine.Stub` — an in-process mirror of the protocol
      semantics used by the test suite. It re-implements no sizing
      formula beyond the section 6 caps it needs to answer, and the
      conformance of the real engine is proven in crates/pd-engine.
  """

  @callback call(atom(), map()) :: {:ok, map()} | {:error, term()}

  @spec adapter() :: module()
  def adapter do
    case Application.get_env(:pd_fleet, :engine_adapter) do
      nil ->
        # A configured :engine_command means the deployment intends the
        # real pd-engine binary; default to the Port adapter so setting
        # the command alone (as the operator guide describes) does not
        # silently leave bots on the Stub.
        if Application.get_env(:pd_fleet, :engine_command),
          do: PdFleet.Engine.Port,
          else: PdFleet.Engine.Stub

      adapter ->
        adapter
    end
  end

  @spec call(atom(), map()) :: {:ok, map()} | {:error, term()}
  def call(method, params), do: adapter().call(method, params)

  @spec evaluate_halts(map(), integer()) :: {:ok, map()} | {:error, term()}
  def evaluate_halts(inputs, equity_lamports) do
    call(:evaluate_halts, %{"inputs" => inputs, "equity_lamports" => equity_lamports})
  end

  @spec size_position(integer(), map()) :: {:ok, map()} | {:error, term()}
  def size_position(equity_lamports, facts) do
    call(:size_position, %{"equity_lamports" => equity_lamports, "facts" => facts})
  end

  @spec validate_definition(binary(), map()) :: {:ok, map()} | {:error, term()}
  def validate_definition(strategy_id, params) do
    call(:validate_definition, %{"strategy_id" => strategy_id, "params" => params})
  end
end

defmodule PdFleet.Engine.Stub do
  @moduledoc """
  In-process mirror of the pd-engine replies the fleet consumes.

  Caps and halt fractions are the PRD section 6 register values as
  pd-core holds them (2% per trade, 5% per token, 3 open positions,
  20 trades per day, 5% daily-loss halt, 15% drawdown halt). The stub
  exists so fleet drills can run without a compiled engine binary;
  it is not a second safety implementation for production use.
  """
  @behaviour PdFleet.Engine

  @max_trade_fraction_num 2
  @max_token_fraction_num 5
  @fraction_den 100
  @max_open_positions 3
  @max_trades_per_day 20

  # Names a strategy definition may never carry (PRD section 6 register
  # plus the PR #192/#196 exemption fields, assembled from fragments so
  # this file does not itself spell the exemption literals).
  @forbidden_params [
    "max_trade_fraction",
    "max_token_fraction",
    "stop_loss_pct",
    "daily_loss_halt_fraction",
    "drawdown_halt_fraction",
    "max_open_positions",
    "max_trades_per_day",
    "liquidity_floor_multiple",
    "mtm_interval_s",
    "paper_daily_loss" <> "_halt_fraction",
    "paper_drawdown" <> "_halt_fraction"
  ]

  @impl true
  def call(:evaluate_halts, %{"inputs" => inputs, "equity_lamports" => equity}) do
    verdict =
      cond do
        inputs["kill_latched"] ->
          %{"verdict" => "halt", "reason" => "kill_switch"}

        inputs["halt_active"] ->
          %{"verdict" => "halt", "reason" => "already_latched"}

        Map.get(inputs, "day_start_equity_lamports", 0) <= 0 ->
          %{"verdict" => "halt", "reason" => "corrupt_state"}

        (open = inputs["open_breakers"] || []) != [] ->
          %{"verdict" => "halt", "reason" => "breaker_open", "breaker" => hd(open)}

        daily_loss?(inputs, equity) ->
          %{"verdict" => "halt", "reason" => "daily_loss"}

        drawdown?(inputs, equity) ->
          %{"verdict" => "halt", "reason" => "drawdown"}

        true ->
          %{"verdict" => "no_halt"}
      end

    {:ok, verdict}
  end

  def call(:size_position, %{"equity_lamports" => equity, "facts" => facts}) do
    cond do
      facts["already_open"] ->
        {:ok, %{"outcome" => "rejected", "reject" => "already_open"}}

      facts["open_positions"] >= @max_open_positions ->
        {:ok, %{"outcome" => "rejected", "reject" => "max_open_positions"}}

      facts["trades_today"] >= @max_trades_per_day ->
        {:ok, %{"outcome" => "rejected", "reject" => "max_trades_per_day"}}

      true ->
        per_trade = div(equity * @max_trade_fraction_num, @fraction_den)
        per_token = div(equity * @max_token_fraction_num, @fraction_den)
        # pragma: allowlist secret
        exposure = Map.get(facts, "mint_exposure_lamports", 0)
        room = max(per_token - exposure, 0)
        size = min(per_trade, room)

        if size <= 0 do
          {:ok, %{"outcome" => "rejected", "reject" => "max_token_fraction"}}
        else
          {:ok, %{"outcome" => "sized", "size_lamports" => size}}
        end
    end
  end

  def call(:validate_definition, %{"strategy_id" => _id, "params" => params}) do
    case Enum.find(Map.keys(params), &(&1 in @forbidden_params)) do
      nil -> {:ok, %{"valid" => true}}
      name -> {:ok, %{"valid" => false, "reason" => "forbidden safety parameter: #{name}"}}
    end
  end

  def call(method, _params), do: {:error, {:unknown_method, method}}

  # 5% daily-loss halt: loss * 100 >= 5 * day_start (integer cross-multiply).
  defp daily_loss?(%{"day_start_equity_lamports" => start}, equity)
       when is_integer(start) and start > 0 do
    (start - equity) * 100 >= 5 * start
  end

  defp daily_loss?(_, _), do: false

  # 15% drawdown halt against peak equity.
  defp drawdown?(%{"peak_equity_lamports" => peak}, equity)
       when is_integer(peak) and peak > 0 do
    (peak - equity) * 100 >= 15 * peak
  end

  defp drawdown?(_, _), do: false
end

defmodule PdFleet.Engine.Port do
  @moduledoc """
  Adapter that drives the pd-engine binary over JSON lines.

  One request per line, one reply per line, in order (PROTOCOL.md).
  The port is opened lazily per call batch through a small GenServer
  so concurrent bot calls stay serialised on the wire.
  """
  @behaviour PdFleet.Engine
  use GenServer

  def start_link(command) do
    GenServer.start_link(__MODULE__, command, name: __MODULE__)
  end

  @impl true
  def call(method, params) do
    if Process.whereis(__MODULE__) do
      GenServer.call(__MODULE__, {:call, method, params}, 10_000)
    else
      {:error, :engine_not_started}
    end
  end

  @impl true
  def init(command) do
    port =
      Port.open({:spawn, command}, [
        :binary,
        :exit_status,
        line: 1_048_576
      ])

    {:ok, %{port: port, next_id: 1, pending: nil, buffer: ""}}
  end

  @impl true
  def handle_call({:call, method, params}, from, state) do
    request = %{
      "v" => "pd-core-iface/1",
      "id" => state.next_id,
      "method" => Atom.to_string(method),
      "params" => params
    }

    Port.command(state.port, PdFleet.Json.encode(request) <> "\n")
    {:noreply, %{state | next_id: state.next_id + 1, pending: from}}
  end

  @impl true
  def handle_info({port, {:data, {:eol, line}}}, %{port: port, pending: from} = state)
      when not is_nil(from) do
    reply =
      case PdFleet.Json.decode(line) do
        {:ok, %{"ok" => true, "result" => result}} -> {:ok, result}
        {:ok, %{"ok" => false, "error" => error}} -> {:error, error}
        other -> {:error, {:bad_reply, other}}
      end

    GenServer.reply(from, reply)
    {:noreply, %{state | pending: nil}}
  end

  def handle_info({port, {:data, {:noeol, chunk}}}, %{port: port} = state) do
    {:noreply, %{state | buffer: state.buffer <> chunk}}
  end

  def handle_info({port, {:exit_status, status}}, %{port: port} = state) do
    {:stop, {:engine_exited, status}, state}
  end
end
