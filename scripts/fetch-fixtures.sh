#!/usr/bin/env bash
# Fetch KiCad demo boards from the KiCad source mirror into fixtures-ext/.
# Uses a shallow, blobless, sparse clone per tag so only demos/ is downloaded.
# fixtures-ext/ is git-ignored and must never be committed.
#
# Also fetches public ODB++ sample jobs into fixtures-ext/odb/ (see
# docs/ODB.md, "Sample data"). Set KDRAFT_SKIP_ODB=1 to skip them.
#
# Usage: scripts/fetch-fixtures.sh [TAG9] [TAG10]
set -euo pipefail

REPO_URL="${KDRAFT_KICAD_MIRROR:-https://github.com/KiCad/kicad-source-mirror.git}"
TAG9="${1:-9.0.9}"
TAG10="${2:-10.0.8}"

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dest="$root/fixtures-ext"
work="$dest/.src"
mkdir -p "$work"

fetch() {
    local tag="$1" major="$2"
    local clone="$work/$tag"
    if [ ! -d "$clone/.git" ]; then
        rm -rf "$clone"
        git clone --quiet --depth 1 --filter=blob:none --sparse --no-checkout \
            --branch "$tag" "$REPO_URL" "$clone"
        git -C "$clone" checkout --quiet "$tag"
    fi
    git -C "$clone" sparse-checkout set --no-cone \
        '/demos/**/*.kicad_pcb' '/demos/**/*.kicad_pro' '/demos/**/*.kicad_wks' '/template/**/*.kicad_wks'
    local out="$dest/$major"
    rm -rf "$out"
    mkdir -p "$out"
    # Flatten demos/<a>/<b>/name.ext into <a>__<b>__name.ext.
    (cd "$clone/demos" && find . \( -name '*.kicad_pcb' -o -name '*.kicad_pro' -o -name '*.kicad_wks' \) -print0) |
        while IFS= read -r -d '' f; do
            rel="${f#./}"
            cp "$clone/demos/$rel" "$out/${rel//\//__}"
        done
    if [ -d "$clone/template" ]; then
        (cd "$clone/template" && find . -name '*.kicad_wks' -print0) |
            while IFS= read -r -d '' f; do
                rel="${f#./}"
                cp "$clone/template/$rel" "$out/template__${rel//\//__}"
            done
    fi
    echo "$tag" > "$out/TAG"
    echo "fetched $(find "$out" -name '*.kicad_pcb' | wc -l) boards, $(find "$out" -name '*.kicad_pro' | wc -l) projects, $(find "$out" -name '*.kicad_wks' | wc -l) sheets for $tag into $out"
}

fetch "$TAG9" 9
fetch "$TAG10" 10

# ODB++ samples from the OdbDesign project's test data repository. The
# repository carries no licence file; the jobs are vendor sample designs
# (Siemens/Mentor "designodb_rigidflex", a Valor NPI sample). They are
# fetched for local tests only and never committed or redistributed.
# Pinned to a commit and checked by SHA-256.
fetch_odb() {
    local url="${KDRAFT_ODB_SAMPLES:-https://github.com/nam20485/OdbDesignTestData.git}"
    local rev="b58ab88253b979df5fbcee56f1afb64263d4cf97"
    local clone="$work/odb-samples"
    if [ ! -d "$clone/.git" ]; then
        rm -rf "$clone"
        git clone --quiet --filter=blob:none --sparse --no-checkout "$url" "$clone"
    fi
    git -C "$clone" sparse-checkout set --no-cone \
        '/TEST_DATA/sample_design.tgz' '/TEST_DATA/designodb_rigidflex.tgz'
    git -C "$clone" checkout --quiet "$rev"
    local out="$dest/odb"
    rm -rf "$out"
    mkdir -p "$out"
    cp "$clone/TEST_DATA/sample_design.tgz" "$clone/TEST_DATA/designodb_rigidflex.tgz" "$out/"
    (cd "$out" && sha256sum -c --quiet - <<'SUMS'
8fa0338f677e55625ac0e4edc029e79d4f82b086f3dff5c073a73920f78f07a7  sample_design.tgz
e67cbbdf95044b0a961fea956ef0e292121755b5de413e95a3265269eb24ee78  designodb_rigidflex.tgz
SUMS
    )
    echo "$rev" > "$out/REV"
    echo "fetched $(find "$out" -name '*.tgz' | wc -l) ODB++ jobs into $out"
}

if [ "${KDRAFT_SKIP_ODB:-0}" != "1" ]; then
    fetch_odb
fi
