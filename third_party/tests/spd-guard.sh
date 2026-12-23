#!/usr/bin/env bash
# Checks that the bundled OpenRGB cannot write to the SPD, the SPD locks or
# the power chips of the memory modules (patches/0008), on a fake bus. No
# hardware is touched.
#
#   third_party/tests/spd-guard.sh             # the tree in third_party/openrgb
#   third_party/tests/spd-guard.sh /path/tree  # another OpenRGB tree
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SRC="${1:-$HERE/../openrgb}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# OpenRGB's log without the rest of OpenRGB.
cat > "$TMP/LogManager.h" <<'STUB'
#pragma once
#include <cstdio>
#define LOG_TRACE(...)   do {} while(0)
#define LOG_DEBUG(...)   do {} while(0)
#define LOG_VERBOSE(...) do {} while(0)
#define LOG_INFO(...)    do {} while(0)
#define LOG_WARNING(...) do {} while(0)
#define LOG_ERROR(...)   do {} while(0)
STUB
"${CXX:-g++}" -std=c++17 -O1 -I"$TMP" -I"$SRC/i2c_smbus" -I"$SRC/SPDAccessor" -I"$SRC/pci_ids" -I"$SRC" \
  "$HERE/spd-guard.cpp" "$SRC/i2c_smbus/i2c_smbus.cpp" "$SRC"/SPDAccessor/*.cpp "$SRC/StringUtils.cpp" \
  -o "$TMP/spd-guard" -lpthread
"$TMP/spd-guard"
