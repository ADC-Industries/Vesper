# Sourced by the server's build scripts (packaging/linux/build-deb.sh,
# packaging/windows/build-server.sh): compiles the Vesper project's YouVersion Platform app key
# into the server (`VESPER_YOUVERSION_KEY`, read by `option_env!` in the `vesper` binary).
#
# The key lives only on the build machine, in a private file (default
# ~/.config/vesper-release/youversion.key, or $VESPER_YOUVERSION_KEY_FILE), never in the
# repository: the repository is public. Nothing here prints it. Without the file (and without
# VESPER_YOUVERSION_KEY already set) the build goes on without a key: the server then shows
# YouVersion as "not configured in this build" until a church saves its own key.
vesper_youversion_key() {
  local file="${VESPER_YOUVERSION_KEY_FILE:-$HOME/.config/vesper-release/youversion.key}"
  if [[ -z "${VESPER_YOUVERSION_KEY:-}" && -r "$file" ]]; then
    VESPER_YOUVERSION_KEY="$(tr -d '[:space:]' < "$file")"
  fi
  if [[ -n "${VESPER_YOUVERSION_KEY:-}" ]]; then
    export VESPER_YOUVERSION_KEY
    echo "YouVersion key: built in"
  else
    unset VESPER_YOUVERSION_KEY
    echo "no YouVersion key: online Bibles not built in"
  fi
}
vesper_youversion_key
