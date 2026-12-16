# ackyDevelop's shell integration for fish (#38).
#
# fish reads this because the app put this folder in XDG_DATA_DIRS. Put that
# back first, so nothing fish starts sees it.
if set -q ACKY_XDG_DATA_DIRS
    set -gx XDG_DATA_DIRS $ACKY_XDG_DATA_DIRS
    set -e ACKY_XDG_DATA_DIRS
else
    set -e XDG_DATA_DIRS
end

if status is-interactive
    function _acky_prompt --on-event fish_prompt
        printf '\e]7;file://%s%s\a' $hostname (string escape --style=url -- $PWD)
    end

    # fish 4 marks its prompts and commands itself.
    if string match -qr '^[0-3]\.' -- $version
        function _acky_mark --on-event fish_prompt
            printf '\e]133;A\a'
        end
        function _acky_preexec --on-event fish_preexec
            printf '\e]133;C\a'
        end
        function _acky_postexec --on-event fish_postexec
            printf '\e]133;D;%s\a' $status
        end
    end

    # sudo drops TERMINFO, without which programs don't know this terminal.
    if set -q TERMINFO; and type -q sudo; and not functions -q sudo
        function sudo --wraps sudo
            if test (count $argv) -eq 0; or string match -q -- '-*' $argv[1]
                command sudo $argv
            else
                command sudo TERMINFO=$TERMINFO $argv
            end
        end
    end
end
