#!/usr/bin/env bash
set -euo pipefail
# Follow a symlink to this script without `readlink -f`, which macOS only has
# from 12.3 on.
cd "$(python3 -c 'import os, sys; print(os.path.dirname(os.path.realpath(sys.argv[1])))' "${BASH_SOURCE[0]}")"
# Install the Giac development package separately. The compiler and linker
# options can also point to an unpacked user-owned dependency prefix.
${CXX:-c++} -std=c++17 -O2 -DHAVE_CONFIG_H ${CPPFLAGS:-} main.cc ${LDFLAGS:-} -lgiac -o "${PPL_CAS_OUTPUT:-ppl-giac-helper}"
