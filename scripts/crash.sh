#!/bin/sh
# Names the source lines of a crash on a node that runs a release:
#
#   scripts/crash.sh v54 0x12345
#
# the address being the `pc` of the node's line `previous boot faulted`
# (bark-fw/README.md, "Hangs and faults"). It builds the release's firmware
# again, in a directory under target/, and looks the address up in it.
#
# The compiler orders the code by the path of the checkout, so the build
# sees its source where the release's had it, GitHub's runner's path, in a
# mount of its own (bubblewrap, `bwrap`). The rest is in the tag: the
# compiler (rust-toolchain.toml) and the crates (Cargo.lock). Releases
# before v54 name no compiler and keep a crash's text, so this is not for
# them.
set -eu
[ $# = 2 ] || { echo "usage: $0 v<N> <pc>" >&2; exit 2; }
tag=$1 pc=$2
root=$(cd "$(dirname "$0")/.." && pwd)
tree=$root/target/crash/$tag
there=/home/runner/work/bark/bark
elf=$tree/bark-fw/target/thumbv7em-none-eabihf/release/bark-fw
if [ ! -f "$elf" ]; then
    mkdir -p "$tree"
    git -C "$root" archive "$tag" | tar -x -C "$tree"
    bwrap --dev-bind / / --tmpfs /home --bind "$HOME" "$HOME" \
        --bind "$tree" "$there" --chdir "$there/bark-fw" \
        env RUSTC_BOOTSTRAP=1 BARK_IMAGE_VERSION="${tag#v}" \
        cargo build --release
fi
# Asked twice, the second answer taken: GNU addr2line 2.42 finds no line for
# one address in five on its first question, and finds it on the second.
addr2line -a -C -f -i -p -e "$elf" "$pc" "$pc" | awk '/^0x/ { n++ } n == 2'
