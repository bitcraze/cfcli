
# ---- cfcli dynamic completion -------------------------------------------
# Appended by build.rs to the clap-generated zsh completion. build.rs also
# rewrites the `_default` action of the param/log/console/flash-target/swarm arguments to
# call the helpers below. Each helper passes the value being completed to
# `cfcli __complete`, which handles comma-separated lists (returning fully-qualified
# tokens) and reads only a local cache (never connects).
# $1 = completion kind. If a second arg is given it becomes the suffix added
# instead of a trailing space: '=' for `name=value` contexts (cursor lands
# after the '='), or '' to just suppress the space for comma-separated lists
# (so the next ',' can be typed). With no second arg, the normal trailing
# space applies.
_cfcli__dyn() {
    local cur="$PREFIX"
    local -a cands
    cands=(${(f)"$(cfcli __complete "$1" "$cur" 2>/dev/null)"})
    (( ${#cands} )) || return
    if (( $# >= 2 )); then
        compadd -U -Q -i "$IPREFIX" -S "$2" -- $cands
    else
        compadd -U -Q -i "$IPREFIX" -- $cands
    fi
}
_cfcli_param_names()   { _cfcli__dyn param-names }
_cfcli_param_set()     { _cfcli__dyn param-names-writable '=' }
_cfcli_config_set()    { _cfcli__dyn config-keys '=' }
_cfcli_log_names()     { _cfcli__dyn log-names '' }
_cfcli_console_paths() { _cfcli__dyn console-paths }
_cfcli_flash_targets() { _cfcli__dyn flash-targets }
_cfcli_swarm_configs() { _cfcli__dyn swarm-configs }
_cfcli_lh_configs()    { _cfcli__dyn lh-configs }
_cfcli_swarm_units()   { _cfcli__dyn swarm-units }
_cfcli_swarm_unit_list() { _cfcli__dyn swarm-units '' }
# `--bin` is a comma-separated list of entries, each `target=file` or a bare
# `file`. Only the current entry (after the last ',') is completed:
# - past its '=': files only;
# - before it: flash target names (adding '=') and files, as two groups,
#   since the entry may be either form.
_cfcli_flash_bin() {
    compset -P '*,'
    if compset -P '*='; then
        _files
        return
    fi
    local -a expl targets
    local ret=1
    targets=(${(f)"$(cfcli __complete flash-targets '' 2>/dev/null)"})
    _description flash-targets expl 'flash target'
    compadd "$expl[@]" -Q -S '=' -a targets && ret=0
    _files && ret=0
    return ret
}
