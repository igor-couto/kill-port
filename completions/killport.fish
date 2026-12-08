# Fish completion for killport.

complete -c killport -f
complete -c killport -s n -l dry-run -d 'List matching processes without terminating them'
complete -c killport -l timeout -r -d 'Seconds to wait for the port to close before forcing an exit'
complete -c killport -s h -l help -d 'Print help'
complete -c killport -s V -l version -d 'Print version'
