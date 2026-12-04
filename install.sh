#!/bin/sh
# Installs localixd for this user on this computer (macOS or Linux, arm64 or x86_64, glibc or
# musl), with no sudo (site/content/docs/running.md, "Install"):
#
#   curl -fsSL https://dl.localix.ai/install.sh | sh
#   curl -fsSL https://dl.localix.ai/install.sh | sh -s -- --version=0.1.0
#
# A release is at https://dl.localix.ai/localixd/<version>/: one static executable per system,
# gzipped (`localixd-<version>-<os>-<arch>.gz`, the same file for glibc and musl), with
# `THIRD_PARTY_NOTICES.txt`. `SHA256SUMS` lists every file, signed as `SHA256SUMS.sig`. This script
# checks the signature against the release key below with `ssh-keygen -Y verify`, the executable
# against SHA256SUMS, and refuses on any mismatch. The executable goes to
# ~/.localixd/bin/localixd-<version> (the one in use before is kept, for a rollback, and no
# other), and ~/.local/bin/localixd links to it. Run again, it installs the same version again or
# a newer one beside it; a `localixd serve` already running keeps its version until it is
# started again. The daemon is a foreground process the person keeps running (tmux, screen).
#
# LOCALIXD_VERSION (or --version=) picks a version, else `latest` names it; LOCALIXD_RELEASE_URL
# moves where releases are read from (an https:// or file:// address).
set -eu

# The release key's public half: the key in the release workflow's LOCALIXD_RELEASE_KEY secret.
# The release workflow refuses to sign with a key whose public half is not this one.
RELEASE_KEY="ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIK5CuI8tXq/x7kk80Jfo+zFAY5yprwcOv1uasCxYLHkt"
NAMESPACE="localixd-release"
RELEASES="https://dl.localix.ai/localixd"

say() { printf '%s\n' "$*" >&2; }
fail() {
  say "localixd: $*"
  exit 1
}

fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --proto '=https,file' --proto-redir '=https' -o "$2" "$1" ||
      fail "could not download $1"
  elif command -v wget >/dev/null 2>&1; then
    case "$1" in
      https://*) wget -q -O "$2" "$1" || fail "could not download $1" ;;
      *) fail "wget reads only https://; install curl to read $1" ;;
    esac
  else
    fail "curl or wget is needed to download"
  fi
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

# The SHA-256 a sums file gives a name, or nothing.
listed() { awk -v name="$2" 'NF == 2 && $2 == name { print $1 }' "$1"; }

# This system as a release names it: <os>-<arch>.
system() {
  case "$(uname -s)" in
    Darwin) os=darwin ;;
    Linux) os=linux ;;
    *) fail "$(uname -s) is not supported: macOS and Linux are" ;;
  esac
  case "$(uname -m)" in
    arm64 | aarch64) arch=arm64 ;;
    x86_64 | amd64) arch=x64 ;;
    *) fail "$(uname -m) is not supported: arm64 and x86_64 are" ;;
  esac
  # A shell under Rosetta says x86_64 on Apple silicon: take the native build.
  if [ "$os" = darwin ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = 1 ]; then
    arch=arm64
  fi
  echo "$os-$arch"
}

version="${LOCALIXD_VERSION:-}"
for arg in "$@"; do
  case "$arg" in
    --version=*) version="${arg#--version=}" ;;
    -h | --help)
      say "usage: install.sh [--version=<version>]"
      exit 0
      ;;
    *) fail "unknown argument $arg" ;;
  esac
done

# Root installs for root, not for the person who typed sudo, so it is refused; except on Android,
# where a Linux distribution runs under proot as a root that is only the app's own user.
android() { [ -n "${ANDROID_ROOT:-}" ] || [ -e /system/build.prop ]; }
[ "$(id -u)" != 0 ] || android || fail "run this as yourself, not as root"
[ -n "${HOME:-}" ] || fail "HOME is not set"
command -v ssh-keygen >/dev/null 2>&1 || fail "ssh-keygen (OpenSSH) is needed to check the release"
command -v gzip >/dev/null 2>&1 || fail "gzip is needed to unpack the release"

releases="${LOCALIXD_RELEASE_URL:-$RELEASES}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT INT TERM

if [ -z "$version" ]; then
  fetch "$releases/latest" "$work/latest"
  version="$(head -n 1 "$work/latest" | tr -d '[:space:]')"
fi
# A version is three numbers: nothing else becomes part of a path.
case "$version" in
  '' | *[!0-9.]* | .* | *. | *..*) fail "$version is not a version" ;;
esac
[ "$(printf '%s' "$version" | tr -cd . | wc -c | tr -d ' ')" = 2 ] || fail "$version is not a version"
base="$releases/$version"
file="localixd-$version-$(system).gz"

fetch "$base/SHA256SUMS" "$work/SHA256SUMS"
fetch "$base/SHA256SUMS.sig" "$work/SHA256SUMS.sig"
printf '%s namespaces="%s" %s\n' "$NAMESPACE" "$NAMESPACE" "$RELEASE_KEY" >"$work/signers"
ssh-keygen -Y verify -f "$work/signers" -I "$NAMESPACE" -n "$NAMESPACE" \
  -s "$work/SHA256SUMS.sig" <"$work/SHA256SUMS" >/dev/null 2>&1 ||
  fail "the release's signature is not the release key's: nothing was installed"
expected="$(listed "$work/SHA256SUMS" "$file")"
[ -n "$expected" ] || fail "localixd $version has no build for $(system): nothing was installed"
fetch "$base/$file" "$work/$file"
[ "$(sha256 "$work/$file")" = "$expected" ] ||
  fail "$file is not the file that was signed: nothing was installed"
gzip -dc "$work/$file" >"$work/localixd" || fail "could not unpack $file"
chmod 755 "$work/localixd"
[ "$(LOCALIXD_HOME="$work/home" "$work/localixd" --version 2>/dev/null)" = "$version" ] ||
  fail "localixd $version does not run here: nothing was installed"

home="$HOME/.localixd"
bins="$home/bin"
mkdir -p "$bins"
chmod 700 "$home"
link="$HOME/.local/bin/localixd"
previous="$(readlink "$link" 2>/dev/null || true)"

# Moved into place whole, so a running daemon keeps the file it started from.
mv -f "$work/localixd" "$bins/.localixd-$version.$$"
mv -f "$bins/.localixd-$version.$$" "$bins/localixd-$version"
for old in "$bins"/localixd-*; do
  [ -e "$old" ] || continue
  case "$old" in "$bins/localixd-$version" | "$previous") ;; *) rm -f "$old" ;; esac
done

mkdir -p "${link%/*}"
ln -sfn "$bins/localixd-$version" "$link.new"
mv -f "$link.new" "$link"
say "Installed localixd $version: $link -> $bins/localixd-$version"
case ":$PATH:" in
  *":${link%/*}:"*) ;;
  *) say "Add ${link%/*} to your PATH to run localixd by name" ;;
esac

say ""
say "Next:"
say "  localixd link <code> --service <url>"
say "      connects this computer to a service you name; adding a machine there shows the code and the URL."
say "  localixd serve"
say "      runs the daemon. Keep it running, for example in tmux:"
say "      tmux new -d -s localixd localixd serve"
say "If localixd serve is running already, stop it and start it again to use this version."
