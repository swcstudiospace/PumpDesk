%% @doc The desk's halt latch (ADR-0006, P2-HOST-06).
%%
%% It starts halted and there is no way to clear it yet: until the ledger is
%% wired in (phase 4) nothing can prove the desk is clear. A crash brings it
%% back halted.
-module(pumpdesk_halt_latch).
-behaviour(gen_statem).

-export([start_link/0, halt/1, status/0]).
-export([init/1, callback_mode/0, halted/3]).

start_link() ->
    gen_statem:start_link({local, ?MODULE}, ?MODULE, [], []).

-spec halt(atom()) -> ok.
halt(Reason) when is_atom(Reason) ->
    gen_statem:call(?MODULE, {halt, Reason}).

-spec status() -> {halted, [atom()]}.
status() ->
    gen_statem:call(?MODULE, status).

callback_mode() ->
    state_functions.

init([]) ->
    {ok, halted, [not_loaded]}.

halted({call, From}, {halt, Reason}, Reasons) ->
    {keep_state, add(Reason, Reasons), [{reply, From, ok}]};
halted({call, From}, status, Reasons) ->
    {keep_state_and_data, [{reply, From, {halted, Reasons}}]}.

add(Reason, Reasons) ->
    case lists:member(Reason, Reasons) of
        true -> Reasons;
        false -> Reasons ++ [Reason]
    end.
