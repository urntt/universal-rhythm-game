#!/usr/bin/env bash
# Build optional, local-only checks against trusted external builds, outside the Cargo workspace.
set -euo pipefail
umask 077

if [[ $# != 3 ]]; then
    printf 'Usage: %s PHIRA_DEPS MAJSIMAI_DLL NEW_OUTPUT_DIR\n' "$0" >&2
    printf '   or: %s --phira-only PHIRA_DEPS NEW_OUTPUT_DIR\n' "$0" >&2
    exit 2
fi

here=$(cd "$(dirname "$0")" && pwd)
out=$3
if [[ $1 == --phira-only ]]; then
    deps=$2
else
    deps=$1
    maj=$2
    : "${DOTNET_ROOT:?Point DOTNET_ROOT at the .NET 10 SDK installation.}"
    sdk=${PROBE_SDK_VERSION:-10.0.405}
    runtime=${PROBE_RUNTIME_VERSION:-10.0.16}
    compiler=$DOTNET_ROOT/sdk/$sdk/Roslyn/bincore/csc.dll
    refs=$DOTNET_ROOT/packs/Microsoft.NETCore.App.Ref/$runtime/ref/net10.0
    if [[ ! -f "$compiler" || ! -d "$refs" || ! -f "$maj" ]]; then
        echo 'Missing SDK, reference assemblies or MajSimai.dll.' >&2
        exit 1
    fi
fi

shopt -s nullglob
libraries=()
crates=(prpr tokio serde_json)
if [[ ${PROBE_RENDER:-0} == 1 ]]; then
    crates+=(macroquad)
fi
for name in "${crates[@]}"; do
    matches=("$deps"/lib"$name"-*.rlib)
    if [[ ${#matches[@]} != 1 ]]; then
        echo "Expected one $name library in a clean prpr-pbc build." >&2
        exit 1
    fi
    libraries+=(--extern "$name=${matches[0]}")
done

mkdir -- "$out"
rustc --edition=2024 "$here/inspect_pez.rs" -L "dependency=$deps" "${libraries[@]}" -o "$out/inspect-pez"

if [[ ${PROBE_RENDER:-0} == 1 ]]; then
    rustc --edition=2024 "$here/render_pez.rs" -L "dependency=$deps" "${libraries[@]}" -o "$out/render-pez"
fi

if [[ $1 == --phira-only ]]; then
    exit 0
fi

references=()
for dll in "$refs"/*.dll; do
    references+=("-r:$dll")
done
cp -- "$maj" "$out/MajSimai.dll"
export DOTNET_CLI_TELEMETRY_OPTOUT=1
"$DOTNET_ROOT/dotnet" "$compiler" -nologo -langversion:14 -nullable:enable -optimize+ -target:exe \
    "-out:$out/InspectSimai.dll" "${references[@]}" "-r:$out/MajSimai.dll" "$here/InspectSimai.cs"
printf '{"runtimeOptions":{"tfm":"net10.0","framework":{"name":"Microsoft.NETCore.App","version":"%s"}}}\n' \
    "$runtime" > "$out/InspectSimai.runtimeconfig.json"
