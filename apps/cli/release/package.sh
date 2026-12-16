#!/usr/bin/env bash
# Packages the release build of `urg` for one target into dist/: a .zip for Windows, a .tar.gz elsewhere. Each archive
# holds the program, the license texts and the licenses of every crate compiled into it.
set -euo pipefail

target="$1"
version=$(cargo metadata --no-deps --format-version 1 --locked |
    jq -r '.packages[] | select(.name == "urg-cli") | .version')
name="urg-${version}-${target}"
stage="dist/${name}"
mkdir -p "${stage}"

case "${target}" in
    *windows*) binary="urg.exe" ;;
    *) binary="urg" ;;
esac
cp "target/${target}/release/${binary}" "${stage}/"
cp LICENSES/MIT.txt "${stage}/LICENSE-MIT.txt"
cp LICENSES/Apache-2.0.txt "${stage}/LICENSE-APACHE.txt"
cp apps/cli/release/README.txt "${stage}/README.txt"
cargo about generate --config about.toml --manifest-path apps/cli/Cargo.toml --target "${target}" \
    --output-file "${stage}/THIRD-PARTY-LICENSES.html" apps/cli/release/about.hbs

cd dist
case "${target}" in
    *windows*) 7z a -tzip "${name}.zip" "${name}" > /dev/null ;;
    *) tar -czf "${name}.tar.gz" "${name}" ;;
esac
rm -rf "${name}"
