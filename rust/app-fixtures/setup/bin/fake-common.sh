# Shared body of the setup fakes (ssh, scp): log argv to $FAKE_LOG (default
# ./fake.log in the case's working directory) and answer what setup.py expects.
#   FAKE_PS          docker ps names printed for the head node
#   FAKE_PS_WORKER   docker ps names printed for any worker (nested ssh)
#   FAKE_PS_RC       exit code of every docker ps probe
#   FAKE_BUSY=1      the `ss -tln` port probe reports BUSY
#   FAKE_FAIL        substring: a call whose argv contains it exits $FAKE_FAIL_RC (1)
fake_main() {
  name=$1; shift
  log=${FAKE_LOG:-fake.log}
  {
    printf '%s' "$name"
    for a in "$@"; do printf ' [%s]' "$a"; done
    printf '\n'
  } >> "$log"
  last=
  for a in "$@"; do last=$a; done
  case "$last" in
    *'read -r HF_TOKEN'*)
      # the token travels on stdin; logged as hex so no secret text lands in a case
      IFS= read -r tok || true
      printf '  stdin hex:%s\n' "$(printf '%s' "$tok" | od -An -tx1 | tr -d ' \n')" >> "$log" ;;
  esac
  if [ -n "$FAKE_FAIL" ]; then
    case "$*" in *"$FAKE_FAIL"*) exit "${FAKE_FAIL_RC:-1}" ;; esac
  fi
  case "$last" in
    'ssh '*'docker ps --format'*)
      [ -n "$FAKE_PS_WORKER" ] && printf '%s\n' "$FAKE_PS_WORKER"
      exit "${FAKE_PS_RC:-0}" ;;
    *'docker ps --format'*)
      [ -n "$FAKE_PS" ] && printf '%s\n' "$FAKE_PS"
      exit "${FAKE_PS_RC:-0}" ;;
    *'ss -tln'*)
      [ "$FAKE_BUSY" = 1 ] && echo BUSY
      exit 0 ;;
  esac
  exit 0
}
