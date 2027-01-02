#!/bin/sh
# Build the pd-strategies Rattle host (U3.3).
#
# Compiles strategies/host.rt (with its per-strategy modules) with the
# estate Rattle compiler into strategies/pd-strategies. The build is
# --unproved: no theorem covers the strategy sources — they are
# semantics-only ports (PRD R-5) and all safety math stays in pd-core.
# The differential parity suite in tests/strategies_parity/ is the
# evidence that the port matches the Python originals.
#
# Environment overrides:
#   PD_RATTLE           rattle compiler wrapper
#                       (default /data/dev/rattle/bin/rattle)
#   PD_RATTLE_LIB_DIR   directory holding the library .rti tree from the
#                       completed U3.1 Bazel build (default below)
#   PD_RATTLE_RUNNER    runner for the compiled binary on this host
#                       (informational; the parity harness uses it)
set -eu

HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PD_RATTLE=${PD_RATTLE:-/data/dev/rattle/bin/rattle}
PD_RATTLE_LIB_DIR=${PD_RATTLE_LIB_DIR:-/data/dev/scratch/pumpdesk-actuarial-rewrite-2027-01-02/gsd-pstack-rattle/rattle/bazel-bin/external/rattle+/library}

LIB=$PD_RATTLE_LIB_DIR
"$PD_RATTLE" build --unproved -O3 \
    --crate-name pd_strategies \
    --output "$HERE/pd-strategies" \
    --library-crates core,os,access,heap,global,alloc,std \
    core="$LIB/core/core.rti" \
    os="$LIB/os/os.rti" \
    access="$LIB/access/access.rti" \
    heap="$LIB/heap/heap.rti" \
    global="$LIB/global/global.rti" \
    alloc="$LIB/alloc/alloc.rti" \
    std="$LIB/std/std.rti" \
    pd_strategies="$HERE/host.rt,core,std"
echo "built $HERE/pd-strategies"
