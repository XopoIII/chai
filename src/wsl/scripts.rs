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
    $0 == "# >>> chai >>>" || $0 == "# >>> chai command >>>" { skip = 1 }
    skip == 1 {
      if ($0 == "# <<< chai <<<" || $0 == "# <<< chai command <<<") skip = 0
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

cat > "$work/proxy" <<'CHAI_BLOCK'
# >>> chai >>>
# chai: Windows service proxy; mirrored WSL reaches the host on loopback
chai_port='{{PORT}}'
chai_token='{{TOKEN}}'
chai_gateway="$(ip route show default 2>/dev/null | awk '{print $3}')"
chai_mode="$(wslinfo --networking-mode 2>/dev/null || true)"
if [ "$chai_mode" = mirrored ]; then
  chai_host=127.0.0.1
else
  chai_host="$chai_gateway"
fi
chai_up() {
  command -v timeout >/dev/null 2>&1 || return 0
  command -v bash >/dev/null 2>&1 || return 0
  timeout 1 bash -c "exec 3<>/dev/tcp/$1/$2" >/dev/null 2>&1
}
if [ -z "$chai_host" ] || ! chai_up "$chai_host" "$chai_port"; then
  chai_host=
  for chai_try in 127.0.0.1 "$chai_gateway"; do
    [ -n "$chai_try" ] || continue
    if chai_up "$chai_try" "$chai_port"; then
      chai_host="$chai_try"
      break
    fi
  done
fi
# chai: telemetry stays off even when the proxy is down
export DO_NOT_TRACK=1
export DISABLE_TELEMETRY=1
export DISABLE_ERROR_REPORTING=1
export OTEL_SDK_DISABLED=true
export ANTIGRAVITY_DISABLE_TELEMETRY=1
if [ -n "$chai_host" ]; then
  if [ -n "$chai_token" ]; then
    chai_url="http://chai:$chai_token@$chai_host:$chai_port"
  else
    chai_url="http://$chai_host:$chai_port"
  fi
  export CLOUD_CODE_URL='{{CLOUD_POSIX}}'
  export HTTPS_PROXY="$chai_url"
  export HTTP_PROXY="$HTTPS_PROXY"
  export ALL_PROXY="$HTTPS_PROXY"
  export https_proxy="$HTTPS_PROXY"
  export http_proxy="$HTTP_PROXY"
  export all_proxy="$HTTPS_PROXY"
  export NO_PROXY="localhost,127.0.0.1,::1"
  export no_proxy="$NO_PROXY"
else
  unset CLOUD_CODE_URL HTTPS_PROXY HTTP_PROXY ALL_PROXY https_proxy http_proxy all_proxy NO_PROXY no_proxy
fi
unset chai_port chai_gateway chai_host chai_try chai_mode chai_token chai_url
unset -f chai_up 2>/dev/null || :
# <<< chai <<<
CHAI_BLOCK

cat > "$work/fish" <<'CHAI_FISH'
# >>> chai >>>
# chai: Windows service proxy; mirrored WSL reaches the host on loopback
set -l chai_port '{{PORT}}'
set -l chai_token '{{TOKEN}}'
set -l chai_gateway (ip route show default 2>/dev/null | awk '{print $3}')
set -l chai_mode (wslinfo --networking-mode 2>/dev/null)
if test "$chai_mode" = mirrored
    set chai_host 127.0.0.1
else
    set chai_host $chai_gateway
end
function _chai_proxy_up
    command -q timeout; or return 0
    command -q bash; or return 0
    timeout 1 bash -c "exec 3<>/dev/tcp/$argv[1]/$argv[2]" 2>/dev/null
end
if test -z "$chai_host"; or not _chai_proxy_up "$chai_host" "$chai_port"
    set chai_host
    for chai_try in 127.0.0.1 $chai_gateway
        if test -n "$chai_try"; and _chai_proxy_up "$chai_try" "$chai_port"
            set chai_host $chai_try
            break
        end
    end
end
# chai: telemetry stays off even when the proxy is down
set -gx DO_NOT_TRACK 1
set -gx DISABLE_TELEMETRY 1
set -gx DISABLE_ERROR_REPORTING 1
set -gx OTEL_SDK_DISABLED true
set -gx ANTIGRAVITY_DISABLE_TELEMETRY 1
if test -n "$chai_host"
    if test -n "$chai_token"
        set -l chai_url "http://chai:$chai_token@$chai_host:$chai_port"
    else
        set -l chai_url "http://$chai_host:$chai_port"
    end
    set -gx CLOUD_CODE_URL '{{CLOUD_FISH}}'
    set -gx HTTPS_PROXY "$chai_url"
    set -gx HTTP_PROXY "$HTTPS_PROXY"
    set -gx ALL_PROXY "$HTTPS_PROXY"
    set -gx https_proxy "$HTTPS_PROXY"
    set -gx http_proxy "$HTTP_PROXY"
    set -gx all_proxy "$HTTPS_PROXY"
    set -gx NO_PROXY "localhost,127.0.0.1,::1"
    set -gx no_proxy "$NO_PROXY"
else
    set -e CLOUD_CODE_URL
    set -e HTTPS_PROXY
    set -e HTTP_PROXY
    set -e ALL_PROXY
    set -e https_proxy
    set -e http_proxy
    set -e all_proxy
    set -e NO_PROXY
    set -e no_proxy
end
set -e chai_url
functions -e _chai_proxy_up
# <<< chai <<<
CHAI_FISH

cat > "$work/command" <<'CHAI_COMMAND'
# >>> chai command >>>
# chai: run the Windows binary from WSL; a native chai wins
{{CHAI_COMMAND}}# <<< chai command <<<
CHAI_COMMAND

cat > "$work/fish_command" <<'CHAI_FISH_COMMAND'
# >>> chai command >>>
# chai: run the Windows binary from WSL; a native chai wins
{{CHAI_FISH_COMMAND}}# <<< chai command <<<
CHAI_FISH_COMMAND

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
    echo "chai-wsl unknown"
    return 0
  fi
  for host in "$first" 127.0.0.1 "$gateway"; do
    [ -n "$host" ] || continue
    if timeout 1 bash -c "exec 3<>/dev/tcp/$host/$port" >/dev/null 2>&1; then
      echo "chai-wsl ok $host:$port"
      return 0
    fi
  done
  echo "chai-wsl down"
}
check
"##;

/// Removes the block from the same files.
pub(super) const REMOVE_SCRIPT: &str = r#"set -eu
for file in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile" "$HOME/.config/fish/config.fish"; do
  [ -f "$file" ] || continue
  sed -i '/^# >>> chai >>>$/,/^# <<< chai <<<$/d' "$file"
  sed -i '/^# >>> chai command >>>$/,/^# <<< chai command <<<$/d' "$file"
done
"#;

#[cfg(windows)]
pub(super) const STALE_SCRIPT: &str = r#"for file in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile" "$HOME/.config/fish/config.fish"; do
  [ -f "$file" ] || continue
  grep -q '^# >>> chai >>>$' "$file" || continue
  grep -q 'wslinfo --networking-mode' "$file" && continue
  exit 0
done
exit 1
"#;
