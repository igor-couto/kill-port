# Fish completion for killport.

complete -c killport -f
complete -c killport -s n -l dry-run -d 'List matching processes without terminating them'
complete -c killport -l json -d 'Print machine-readable JSON instead of the text output'
complete -c killport -l list -d 'List every process listening on a TCP port and exit'
complete -c killport -s q -l quiet -d 'Print nothing on success; errors still go to standard error'
complete -c killport -l skip-protected -d 'Skip protected processes and terminate the others'
complete -c killport -l timeout -r -d 'Seconds to wait for the port to close before forcing an exit'
complete -c killport -s h -l help -d 'Print help'
complete -c killport -s V -l version -d 'Print version'
