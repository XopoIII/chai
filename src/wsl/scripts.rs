//! Shell blocks written into every WSL2 distribution.
//!
//! The installer rewrites these exact strings in the user's startup files, so
//! they live apart from the Rust logic that drives them.

/// Shell block written inside every distribution.
///
/// The block runs on every shell start, so it must pick a host that works on
/// the live network: mirrored WSL shares the Windows loopback, while the NAT
/// mode uses the default gateway. A proxy that does not answer is left out of
/// the environment instead of breaking every program in the distribution.
pub(super) const INSTALL_SCRIPT: &str = r##"set -eu
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

strip() {
  file="$1"
  [ -f "$file" ] || return 0
  awk '
    $0 == "# >>> chipai >>>" || $0 == "# >>> chipai command >>>" { skip = 1 }
    skip == 1 {
      if ($0 == "# <<< chipai <<<" || $0 == "# <<< chipai command <<<") skip = 0
      next
    }
    { line[++count] = $0 }
    END {
      while (count > 0 && line[count] == "") count--
      for (i = 1; i <= count; i++) print line[i]
    }
  ' "$file" > "$work/strip" && cat "$work/strip" > "$file"
}

write_blocks() {
  file="$1"
  proxy="$2"
  command="$3"
  [ -f "$file" ] || return 0
  strip "$file"
  if [ -s "$file" ]; then
    printf '\n' >> "$file"
  fi
  cat "$proxy" >> "$file"
  printf '\n' >> "$file"
  cat "$command" >> "$file"
}

cat > "$work/proxy" <<'CHIPAI_BLOCK'
# >>> chipai >>>
# chipai: Windows service proxy; mirrored WSL reaches the host on loopback
chipai_port='{{PORT}}'
chipai_gateway="$(ip route show default 2>/dev/null | awk '{print $3}')"
chipai_mode="$(wslinfo --networking-mode 2>/dev/null || true)"
if [ "$chipai_mode" = mirrored ]; then
  chipai_host=127.0.0.1
else
  chipai_host="$chipai_gateway"
fi
chipai_up() {
  command -v timeout >/dev/null 2>&1 || return 0
  command -v bash >/dev/null 2>&1 || return 0
  timeout 1 bash -c "exec 3<>/dev/tcp/$1/$2" >/dev/null 2>&1
}
if [ -z "$chipai_host" ] || ! chipai_up "$chipai_host" "$chipai_port"; then
  chipai_host=
  for chipai_try in 127.0.0.1 "$chipai_gateway"; do
    [ -n "$chipai_try" ] || continue
    if chipai_up "$chipai_try" "$chipai_port"; then
      chipai_host="$chipai_try"
      break
    fi
  done
fi
if [ -n "$chipai_host" ]; then
  export CLOUD_CODE_URL='{{CLOUD_POSIX}}'
  export HTTPS_PROXY="http://$chipai_host:$chipai_port"
  export HTTP_PROXY="$HTTPS_PROXY"
  export https_proxy="$HTTPS_PROXY"
  export http_proxy="$HTTP_PROXY"
  export NO_PROXY="localhost,127.0.0.1,::1"
  export no_proxy="$NO_PROXY"
else
  unset CLOUD_CODE_URL HTTPS_PROXY HTTP_PROXY https_proxy http_proxy NO_PROXY no_proxy
fi
unset chipai_port chipai_gateway chipai_host chipai_try chipai_mode
unset -f chipai_up 2>/dev/null || :
# <<< chipai <<<
CHIPAI_BLOCK

cat > "$work/fish" <<'CHIPAI_FISH'
# >>> chipai >>>
# chipai: Windows service proxy; mirrored WSL reaches the host on loopback
set -l chipai_port '{{PORT}}'
set -l chipai_gateway (ip route show default 2>/dev/null | awk '{print $3}')
set -l chipai_mode (wslinfo --networking-mode 2>/dev/null)
if test "$chipai_mode" = mirrored
    set chipai_host 127.0.0.1
else
    set chipai_host $chipai_gateway
end
function _chipai_proxy_up
    command -q timeout; or return 0
    command -q bash; or return 0
    timeout 1 bash -c "exec 3<>/dev/tcp/$argv[1]/$argv[2]" 2>/dev/null
end
if test -z "$chipai_host"; or not _chipai_proxy_up "$chipai_host" "$chipai_port"
    set chipai_host
    for chipai_try in 127.0.0.1 $chipai_gateway
        if test -n "$chipai_try"; and _chipai_proxy_up "$chipai_try" "$chipai_port"
            set chipai_host $chipai_try
            break
        end
    end
end
if test -n "$chipai_host"
    set -gx CLOUD_CODE_URL '{{CLOUD_FISH}}'
    set -gx HTTPS_PROXY "http://$chipai_host:$chipai_port"
    set -gx HTTP_PROXY "$HTTPS_PROXY"
    set -gx https_proxy "$HTTPS_PROXY"
    set -gx http_proxy "$HTTP_PROXY"
    set -gx NO_PROXY "localhost,127.0.0.1,::1"
    set -gx no_proxy "$NO_PROXY"
else
    set -e CLOUD_CODE_URL
    set -e HTTPS_PROXY
    set -e HTTP_PROXY
    set -e https_proxy
    set -e http_proxy
    set -e NO_PROXY
    set -e no_proxy
end
functions -e _chipai_proxy_up
# <<< chipai <<<
CHIPAI_FISH

cat > "$work/command" <<'CHIPAI_COMMAND'
# >>> chipai command >>>
# chipai: run the Windows binary from WSL; a native chipai wins
{{CHIPAI_COMMAND}}# <<< chipai command <<<
CHIPAI_COMMAND

cat > "$work/fish_command" <<'CHIPAI_FISH_COMMAND'
# >>> chipai command >>>
# chipai: run the Windows binary from WSL; a native chipai wins
{{CHIPAI_FISH_COMMAND}}# <<< chipai command <<<
CHIPAI_FISH_COMMAND

for file in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile"; do
  write_blocks "$file" "$work/proxy" "$work/command"
done

fish_dir="$HOME/.config/fish"
if [ -d "$fish_dir" ]; then
  fish_file="$fish_dir/config.fish"
  [ -f "$fish_file" ] || : > "$fish_file"
  write_blocks "$fish_file" "$work/fish" "$work/fish_command"
fi

check() {
  port='{{PORT}}'
  gateway="$(ip route show default 2>/dev/null | awk '{print $3}')"
  mode="$(wslinfo --networking-mode 2>/dev/null || true)"
  if [ "$mode" = mirrored ]; then
    first=127.0.0.1
  else
    first="$gateway"
  fi
  if ! command -v timeout >/dev/null 2>&1 || ! command -v bash >/dev/null 2>&1; then
    echo "chipai-wsl unknown"
    return 0
  fi
  for host in "$first" 127.0.0.1 "$gateway"; do
    [ -n "$host" ] || continue
    if timeout 1 bash -c "exec 3<>/dev/tcp/$host/$port" >/dev/null 2>&1; then
      echo "chipai-wsl ok $host:$port"
      return 0
    fi
  done
  echo "chipai-wsl down"
}
check
"##;

/// Removes the block from the same files.
pub(super) const REMOVE_SCRIPT: &str = r#"set -eu
for file in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile" "$HOME/.config/fish/config.fish"; do
  [ -f "$file" ] || continue
  sed -i '/^# >>> chipai >>>$/,/^# <<< chipai <<<$/d' "$file"
  sed -i '/^# >>> chipai command >>>$/,/^# <<< chipai command <<<$/d' "$file"
done
"#;

#[cfg(windows)]
pub(super) const STALE_SCRIPT: &str = r#"for file in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile" "$HOME/.config/fish/config.fish"; do
  [ -f "$file" ] || continue
  grep -q '^# >>> chipai >>>$' "$file" || continue
  grep -q 'wslinfo --networking-mode' "$file" && continue
  exit 0
done
exit 1
"#;
