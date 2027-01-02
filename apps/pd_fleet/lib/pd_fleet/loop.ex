defmodule PdFleet.Loop do
  @moduledoc """
  Self-learning loop orchestration (U4.3). The fleet app
  orchestrates; pd-eval judges (PdFleet.PromotionRule states the
  same promotion-rule/1 the Rust crate implements).

  Lifecycle, with the PRD section 5 guards:

      candidate --(complete parameter set + at least 1 recorded
                    evaluation dataset)--> evaluating
      evaluating --(promotion rule passes)--> paper-deployed
      evaluating --(rule fails or evidence insufficient)--> retired
      paper-deployed --(safety-parameter breach or operator
                    retire)--> retired

  Authority bounds: the loop generates, evaluates, promotes within
  the rule, and retires. It has no write path to section 6 safety
  parameters, position limits, its own promotion rule, or
  halt/breaker configuration; a candidate definition carrying such a
  parameter is refused by engine validation at submission, before
  any evaluation.

  Hysteresis and budgets (defaults; configurable under
  `config :pd_fleet, :loop`): a minimum dwell per state, a cap on
  concurrent evaluations, a cap on promotions per period, and an
  automatic pause with an operator alert when retirements spike in
  a window. An evidence freeze stops promotions and never stops
  safety retirements.

  With one real recorded dataset in existence (PRD R-7), the
  two-dataset rule keeps real promotions frozen by construction;
  that is the rule working, not a defect.
  """
  use GenServer

  # Client API

  def start_link(opts \\ []) do
    GenServer.start_link(__MODULE__, opts, name: __MODULE__)
  end

  @spec submit_candidate(binary(), binary(), map(), [binary()]) ::
          {:ok, map()} | {:error, term()}
  def submit_candidate(candidate_id, strategy_id, params, generation_dataset_ids) do
    GenServer.call(
      __MODULE__,
      {:submit, candidate_id, strategy_id, params, generation_dataset_ids}
    )
  end

  @spec record_evaluation(binary(), [map()], [map()]) ::
          {:ok, map()} | {:error, term()}
  def record_evaluation(candidate_id, datasets, incumbent) do
    GenServer.call(__MODULE__, {:evaluate, candidate_id, datasets, incumbent})
  end

  @spec retire(binary(), binary()) :: {:ok, map()} | {:error, term()}
  def retire(candidate_id, reason) do
    GenServer.call(__MODULE__, {:retire, candidate_id, reason})
  end

  @spec freeze_promotions(boolean()) :: :ok
  def freeze_promotions(frozen) when is_boolean(frozen) do
    GenServer.call(__MODULE__, {:freeze, frozen})
  end

  @spec candidate(binary()) :: map() | nil
  def candidate(candidate_id), do: GenServer.call(__MODULE__, {:candidate, candidate_id})

  @spec loop_state() :: map()
  def loop_state, do: GenServer.call(__MODULE__, :loop_state)

  # Server

  @impl true
  def init(_opts) do
    cfg = Application.get_env(:pd_fleet, :loop, %{})

    {:ok,
     %{
       candidates: %{},
       promotions: [],
       retirements: [],
       paused: false,
       frozen: false,
       min_dwell_ms: Map.get(cfg, :min_dwell_ms, 60_000),
       max_concurrent_evaluations: Map.get(cfg, :max_concurrent_evaluations, 2),
       max_promotions_per_period: Map.get(cfg, :max_promotions_per_period, 3),
       period_ms: Map.get(cfg, :period_ms, 86_400_000),
       retire_spike_threshold: Map.get(cfg, :retire_spike_threshold, 5),
       retire_spike_window_ms: Map.get(cfg, :retire_spike_window_ms, 3_600_000)
     }}
  end

  @impl true
  def handle_call({:submit, _id, _strategy, _params, _gen}, _from, %{paused: true} = state) do
    {:reply, {:error, :loop_paused}, state}
  end

  def handle_call({:submit, id, strategy_id, params, generation_ids}, _from, state) do
    cond do
      Map.has_key?(state.candidates, id) ->
        {:reply, {:error, :duplicate_candidate}, state}

      true ->
        case PdFleet.Engine.validate_definition(strategy_id, stringify(params)) do
          {:ok, %{"valid" => true}} ->
            candidate = %{
              candidate_id: id,
              strategy_id: strategy_id,
              params: params,
              generation_dataset_ids: generation_ids,
              state: :candidate,
              state_since_ms: now_ms(),
              reason: nil
            }

            state = %{state | candidates: Map.put(state.candidates, id, candidate)}

            if map_size(params) > 0 and length(generation_ids) >= 1 do
              if evaluating_count(state) >= state.max_concurrent_evaluations do
                {:reply, {:ok, candidate}, state}
              else
                candidate = transition(state, candidate, :evaluating, %{})
                {:reply, {:ok, candidate}, put_candidate(state, candidate)}
              end
            else
              {:reply, {:ok, candidate}, state}
            end

          {:ok, %{"valid" => false, "reason" => reason}} ->
            PdFleet.Ledger.append(:candidate_refused, %{
              candidate_id: id,
              reason: reason
            })

            {:reply, {:error, {:invalid_definition, reason}}, state}

          {:error, _} = err ->
            {:reply, err, state}
        end
    end
  end

  def handle_call({:evaluate, id, datasets, incumbent}, _from, state) do
    case Map.fetch(state.candidates, id) do
      :error ->
        {:reply, {:error, :unknown_candidate}, state}

      {:ok, %{state: :evaluating} = candidate} ->
        cond do
          now_ms() - candidate.state_since_ms < state.min_dwell_ms ->
            {:reply, {:error, :minimum_dwell_not_met}, state}

          true ->
            case PdFleet.PromotionRule.decide(
                   candidate.generation_dataset_ids,
                   datasets,
                   incumbent
                 ) do
              {:promote, evidence} ->
                cond do
                  state.frozen ->
                    PdFleet.Ledger.append(:promotion_frozen, %{
                      candidate_id: id,
                      rule_version: evidence.rule_version
                    })

                    {:reply, {:error, :promotions_frozen}, state}

                  promotions_in_period(state) >= state.max_promotions_per_period ->
                    {:reply, {:error, :promotion_budget_exhausted}, state}

                  true ->
                    candidate = transition(state, candidate, :paper_deployed, evidence)
                    state = put_candidate(state, candidate)
                    state = %{state | promotions: [now_ms() | state.promotions]}
                    {:reply, {:ok, candidate}, state}
                end

              {:refuse, reason, detail} ->
                candidate =
                  transition(state, candidate, :retired, %{
                    refusal: Atom.to_string(reason),
                    detail: to_string(detail)
                  })

                state = state |> put_candidate(candidate) |> note_retirement()
                {:reply, {:ok, candidate}, state}
            end
        end

      {:ok, candidate} ->
        {:reply, {:error, {:not_evaluating, candidate.state}}, state}
    end
  end

  def handle_call({:retire, id, reason}, _from, state) do
    case Map.fetch(state.candidates, id) do
      :error ->
        {:reply, {:error, :unknown_candidate}, state}

      {:ok, %{state: :retired}} ->
        {:reply, {:error, :already_retired}, state}

      {:ok, candidate} ->
        # Safety retirements are never frozen and never paused.
        candidate = transition(state, candidate, :retired, %{retire_reason: reason})
        state = state |> put_candidate(candidate) |> note_retirement()
        {:reply, {:ok, candidate}, state}
    end
  end

  def handle_call({:freeze, frozen}, _from, state) do
    PdFleet.Ledger.append(:promotions_freeze_set, %{frozen: frozen})
    {:reply, :ok, %{state | frozen: frozen}}
  end

  def handle_call({:candidate, id}, _from, state) do
    {:reply, Map.get(state.candidates, id), state}
  end

  def handle_call(:loop_state, _from, state) do
    reply = %{
      paused: state.paused,
      frozen: state.frozen,
      promotions_in_period: promotions_in_period(state),
      candidates: state.candidates
    }

    {:reply, reply, state}
  end

  # Internals

  defp now_ms, do: System.monotonic_time(:millisecond)

  defp evaluating_count(state) do
    Enum.count(state.candidates, fn {_id, c} -> c.state == :evaluating end)
  end

  defp promotions_in_period(state) do
    cutoff = now_ms() - state.period_ms
    Enum.count(state.promotions, &(&1 >= cutoff))
  end

  defp put_candidate(state, candidate) do
    %{state | candidates: Map.put(state.candidates, candidate.candidate_id, candidate)}
  end

  defp transition(_state, candidate, to, evidence) do
    PdFleet.Ledger.append(:candidate_transition, %{
      candidate_id: candidate.candidate_id,
      from: Atom.to_string(candidate.state),
      to: Atom.to_string(to),
      dataset_ids: Map.get(evidence, :dataset_ids, candidate.generation_dataset_ids),
      scorecard_hash: Map.get(evidence, :scorecard_hash),
      rule_version: PdFleet.PromotionRule.rule_version(),
      detail: Map.get(evidence, :detail) || Map.get(evidence, :retire_reason)
    })

    %{candidate | state: to, state_since_ms: now_ms(), reason: Map.get(evidence, :detail)}
  end

  defp note_retirement(state) do
    now = now_ms()
    cutoff = now - state.retire_spike_window_ms
    retirements = Enum.filter([now | state.retirements], &(&1 >= cutoff))
    state = %{state | retirements: retirements}

    if length(retirements) >= state.retire_spike_threshold and not state.paused do
      PdFleet.Ledger.append(:loop_paused, %{
        reason: "retirement_spike",
        retirements_in_window: length(retirements)
      })

      PdFleet.Ledger.append(:operator_alert, %{
        kind: "loop_paused",
        reason: "retirement_spike"
      })

      %{state | paused: true}
    else
      state
    end
  end

  defp stringify(params) do
    Map.new(params, fn {k, v} -> {to_string(k), v} end)
  end
end
