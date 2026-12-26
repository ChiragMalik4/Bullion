# Logs in as both roles, inside the container. Sent to `sh` by roles.mjs, with the content of
# a PostgreSQL password file on standard input.
#
# The file exists only in the memory of the container (/dev/shm), only for its owner, and
# only while this script runs, however it ends.
set -eu
umask 077
PGPASSFILE=$(mktemp /dev/shm/bullion-pgpass.XXXXXXXX)
export PGPASSFILE
trap 'rm -f "$PGPASSFILE"' EXIT
trap 'exit 1' HUP INT TERM
cat > "$PGPASSFILE"

# The image trusts connections over the socket and 127.0.0.1, so only the network address of
# the container makes PostgreSQL ask for the password.
address=$(hostname -i | cut -d ' ' -f 1)
for role in bullion_migrator bullion_app; do
  answer=$(psql -X -w -At -h "$address" -U "$role" -d "$POSTGRES_DB" -c 'SELECT current_user')
  test "$answer" = "$role"
done
