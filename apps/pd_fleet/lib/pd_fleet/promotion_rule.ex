defmodule PdFleet.PromotionRule do
  @moduledoc """
  The promotion rule, promotion-rule/1 — the fleet-side statement of
  the rule pd-eval (crates/pd-eval) judges in Rust. The two
  implementations are kept to the same rule version and the same
  fixtures: a candidate promotes on a win on two independent
  recorded datasets, disjoint from its generation set, beating the
  incumbent on net PnL per dataset while satisfying the inherited
  floors (profit factor >= 1.2, drawdown <= 0.15, >= 50 closed
  trades per dataset), with the degraded-input run held to the same
  floors and the same PnL bar (hostile evaluation).

  This module is pure: it decides, it does not transition state and
  it writes nothing. PdFleet.Loop owns transitions and evidence.
  """

  @rule_version "promotion-rule/1"
  @min_datasets 2
  @min_profit_factor 1.2
  @max_drawdown 0.15
  @min_closed_trades 50

  @spec rule_version() :: binary()
  def rule_version, do: @rule_version

  @doc """
  Decide on a candidate.

  `datasets` and `incumbent` are lists of evaluation maps:
  `%{dataset_id:, clean: scorecard, degraded: scorecard}` where a
  scorecard is `%{net_pnl_lamports:, profit_factor:, max_drawdown:,
  worst_window_drawdown:, closed_trades:}`.
  """
  @spec decide([binary()], [map()], [map()]) ::
          {:promote, map()} | {:refuse, atom(), term()}
  def decide(generation_dataset_ids, datasets, incumbent) do
    cond do
      length(datasets) < @min_datasets ->
        {:refuse, :insufficient_datasets, length(datasets)}

      overlap = Enum.find(datasets, &(&1.dataset_id in generation_dataset_ids)) ->
        {:refuse, :overlapping_dataset, overlap.dataset_id}

      true ->
        case check_datasets(datasets, incumbent) do
          :ok ->
            {:promote,
             %{
               dataset_ids: Enum.map(datasets, & &1.dataset_id),
               scorecard_hash: scorecard_hash(datasets),
               rule_version: @rule_version
             }}

          {:refuse, _, _} = refusal ->
            refusal
        end
    end
  end

  @spec scorecard_hash([map()]) :: binary()
  def scorecard_hash(datasets) do
    canonical =
      datasets
      |> Enum.sort_by(& &1.dataset_id)
      |> Enum.map(fn d ->
        [
          d.dataset_id,
          d.clean.net_pnl_lamports,
          d.clean.profit_factor,
          d.clean.max_drawdown,
          d.clean.worst_window_drawdown,
          d.clean.closed_trades,
          d.degraded.net_pnl_lamports,
          d.degraded.profit_factor,
          d.degraded.max_drawdown,
          d.degraded.worst_window_drawdown,
          d.degraded.closed_trades
        ]
      end)

    :crypto.hash(:sha256, :erlang.term_to_binary(canonical))
    |> Base.encode16(case: :lower)
  end

  defp check_datasets(datasets, incumbent) do
    Enum.reduce_while(datasets, :ok, fn eval, :ok ->
      case Enum.find(incumbent, &(&1.dataset_id == eval.dataset_id)) do
        nil ->
          {:halt, {:refuse, :incumbent_missing, eval.dataset_id}}

        inc ->
          cond do
            not floors?(eval.clean) ->
              {:halt, {:refuse, :floors_not_met, eval.dataset_id}}

            eval.clean.net_pnl_lamports <= inc.clean.net_pnl_lamports ->
              {:halt, {:refuse, :does_not_beat_incumbent, eval.dataset_id}}

            not floors?(eval.degraded) ->
              {:halt, {:refuse, :degraded_run_fails, eval.dataset_id}}

            eval.degraded.net_pnl_lamports <= inc.degraded.net_pnl_lamports ->
              {:halt, {:refuse, :degraded_run_fails, eval.dataset_id}}

            true ->
              {:cont, :ok}
          end
      end
    end)
  end

  defp floors?(card) do
    card.profit_factor >= @min_profit_factor and
      card.max_drawdown <= @max_drawdown and
      card.worst_window_drawdown <= @max_drawdown and
      card.closed_trades >= @min_closed_trades
  end
end
