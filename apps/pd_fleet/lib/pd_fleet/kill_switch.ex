defmodule PdFleet.KillSwitch do
  @moduledoc """
  The kill switch as a fleet primitive (port of
  src/pumpgrok/risk/killswitch.py semantics).

  One operator action latches the switch; while latched, the fleet's
  bot supervisor refuses new order intents from every bot. The latch
  survives bot restarts because its state is a ledger fold
  (KillSwitchSet without a later KillSwitchCleared).

  Clearing is human-only and consumes a one-time approval:

    * an approval is recorded first as an ApprovalGranted ledger
      event with kind "killswitch_clear" and a unique id;
    * `clear/2` refuses a seat-shaped clearer id (bot-0N-...), refuses
      an unknown or already-consumed approval, and on success appends
      KillSwitchCleared, which consumes the approval.
  """
  use GenServer

  @seat_pattern ~r/^bot-0[0-9]-[a-z-]+$/

  # Client API

  def start_link(opts \\ []) do
    GenServer.start_link(__MODULE__, opts, name: __MODULE__)
  end

  @spec latched?() :: boolean()
  def latched?, do: GenServer.call(__MODULE__, :latched?)

  @spec latch(binary(), binary()) :: {:ok, map()} | {:error, term()}
  def latch(reason, by), do: GenServer.call(__MODULE__, {:latch, reason, by})

  @spec grant_clear_approval(binary()) :: {:ok, binary()} | {:error, term()}
  def grant_clear_approval(granted_by) do
    if seat?(granted_by) do
      {:error, :approvals_are_human_only}
    else
      id = "approval-" <> Base.encode16(:crypto.strong_rand_bytes(8), case: :lower)

      PdFleet.Ledger.append(:approval_granted, %{
        approval_id: id,
        kind: "killswitch_clear",
        granted_by: granted_by
      })

      {:ok, id}
    end
  end

  @spec clear(binary(), binary()) :: {:ok, map()} | {:error, term()}
  def clear(approval_id, cleared_by) do
    cond do
      seat?(cleared_by) ->
        {:error, :clear_is_human_only}

      not approval_available?(approval_id) ->
        {:error, :approval_missing_or_consumed}

      true ->
        GenServer.call(__MODULE__, {:clear, approval_id, cleared_by})
    end
  end

  defp seat?(id) when is_binary(id), do: Regex.match?(@seat_pattern, id)
  defp seat?(_), do: false

  defp approval_available?(approval_id) do
    events = PdFleet.Ledger.events()

    granted? =
      Enum.any?(
        events,
        &(&1.type == :approval_granted and &1.payload.approval_id == approval_id and
            &1.payload.kind == "killswitch_clear")
      )

    consumed? =
      Enum.any?(
        events,
        &(&1.type == :kill_switch_cleared and &1.payload.approval_id == approval_id)
      )

    granted? and not consumed?
  end

  # Server: the latched flag is a cache of the ledger fold; it is
  # rebuilt from the ledger at init so a node restart keeps the latch.

  @impl true
  def init(_opts) do
    {:ok, %{latched: fold_latched(PdFleet.Ledger.events())}}
  end

  @impl true
  def handle_call(:latched?, _from, state), do: {:reply, state.latched, state}

  def handle_call({:latch, reason, by}, _from, state) do
    event =
      PdFleet.Ledger.append(:kill_switch_set, %{reason: reason, set_by: by})

    {:reply, {:ok, event}, %{state | latched: true}}
  end

  def handle_call({:clear, approval_id, cleared_by}, _from, state) do
    if state.latched do
      event =
        PdFleet.Ledger.append(:kill_switch_cleared, %{
          approval_id: approval_id,
          cleared_by: cleared_by
        })

      {:reply, {:ok, event}, %{state | latched: false}}
    else
      {:reply, {:error, :not_latched}, state}
    end
  end

  @doc false
  def fold_latched(events) do
    Enum.reduce(events, false, fn
      %{type: :kill_switch_set}, _acc -> true
      %{type: :kill_switch_cleared}, _acc -> false
      _event, acc -> acc
    end)
  end
end
