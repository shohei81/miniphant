#!/bin/sh
# Compares the tools each connector's live server lists with what the
# catalogue says of them (`reads` and `outward` in
# crates/mphantd/connectors.toml), as the GitHub check of #18 did by hand.
#
#   scripts/connectors-drift.sh [name…]
#
# For the browser, the tools its `[connector.screen]` table lets a bot use
# (`free`, `judged`) and its `ask` are compared instead, and its `refuse`
# counts as named; the hub lists no others, so a new tool of the server
# shows only once one of them is gone.
#
# Run it signed in: `mph` logged in to a hub (MPHANT_HOME picks which, see
# docs/connectors-live.md) on which the connectors are added and signed in
# to. It asks the hub for each server's tools with `mph app tools <name>`;
# the hub reaches the service with the user's own sign-in, and nothing is
# called. Without names it goes through the whole catalogue and passes over
# the connectors the hub cannot reach yet.
#
# For each connector it prints the tools the server lists that the catalogue
# does not name (decide whether each reads or is outward, and check the
# entry's `ask` and `refuse`), and the ones the catalogue names that the
# server no longer lists. It exits 1 if anything differs.
#
#   MPH=path/to/mph       the CLI to use (default: mph on PATH)
#   CATALOGUE=file.toml   the catalogue to compare with
#
# Plain sh and awk, so it runs on a bare macOS or Linux.
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
MPH="${MPH:-mph}"
CATALOGUE="${CATALOGUE:-$here/../crates/mphantd/connectors.toml}"
command -v "$MPH" >/dev/null || { echo "connectors-drift: no \`$MPH\`; set MPH" >&2; exit 2; }

work="$(mktemp -d "${TMPDIR:-/tmp}/connectors-drift.XXXXXX")"
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Bytes, not characters: the JSON is split one byte at a time, and names
# sort as their code points do.
LC_ALL=C
export LC_ALL

# The catalogue's own layout, read without a TOML library: each entry starts
# at `[[connector]]`, and its plain keys come before its tables. Out come,
# tab-separated, `E name` for each entry in the catalogue's order, then
# `N name pattern` for each tool it names and `R name pattern` for each the
# browser refuses. A name given twice keeps its first place and its last
# entry.
awk '
function start() {
	if (name != "") finish()
	name = ""; section = "plain"; listing = ""
	delete got
	n_reads = n_outward = n_ask = n_free = n_judged = n_refuse = 0
	screened = 0
}
# The quoted strings of a list once its closing bracket is in.
function took(key, body,   s, q) {
	got[key] = 1
	s = body
	while (match(s, /"[^"]+"/)) {
		q = substr(s, RSTART + 1, RLENGTH - 2)
		s = substr(s, RSTART + RLENGTH)
		if (key == "plain:reads") reads[++n_reads] = q
		else if (key == "plain:outward") outward[++n_outward] = q
		else if (key == "plain:ask") ask[++n_ask] = q
		else if (key == "screen:free") free[++n_free] = q
		else if (key == "screen:judged") judged[++n_judged] = q
		else if (key == "screen:refuse") refuse[++n_refuse] = q
	}
}
# A list may run over several lines up to its first closing bracket.
function more(text,   at) {
	at = index(text, "]")
	if (at) {
		took(listing, pending substr(text, 1, at - 1))
		listing = ""
	} else {
		pending = pending text "\n"
	}
}
function finish(   i, k, line) {
	if (!(name in seen)) { seen[name] = 1; order[++n_order] = name }
	k = 0
	if (screened) {
		for (i = 1; i <= n_free; i++) line[++k] = free[i]
		for (i = 1; i <= n_judged; i++) line[++k] = judged[i]
		for (i = 1; i <= n_ask; i++) line[++k] = ask[i]
	}
	# Without a screen table, or with an empty one, the reads and outward.
	if (k == 0) {
		for (i = 1; i <= n_reads; i++) line[++k] = reads[i]
		for (i = 1; i <= n_outward; i++) line[++k] = outward[i]
	}
	named[name] = ""
	for (i = 1; i <= k; i++) named[name] = named[name] "N\t" name "\t" line[i] "\n"
	refused[name] = ""
	if (screened)
		for (i = 1; i <= n_refuse; i++) refused[name] = refused[name] "R\t" name "\t" refuse[i] "\n"
}
/^\[\[connector\]\][ \t\r\f\v]*$/ { start(); inside = 1; next }
!inside { next }
listing != "" { more($0); next }
/^\[/ {
	if (section == "plain") section = "tables"
	else if (section == "screen") section = "after"
	if (section == "tables" && !screened && $0 ~ /^\[connector\.screen\][ \t\r\f\v]*$/) {
		section = "screen"; screened = 1
	}
	next
}
section == "plain" && name == "" && match($0, /^name[ \t]*=[ \t]*"[^"]+"/) {
	name = substr($0, RSTART, RLENGTH)
	sub(/^name[ \t]*=[ \t]*"/, "", name)
	sub(/"$/, "", name)
}
section == "plain" || section == "screen" {
	if (match($0, /^[A-Za-z_]+[ \t]*=[ \t]*\[/)) {
		key = substr($0, 1, RLENGTH)
		sub(/[ \t]*=.*/, "", key)
		key = section ":" key
		if (!(key in got) && (key ~ /^plain:(reads|outward|ask)$/ || key ~ /^screen:(free|judged|refuse)$/)) {
			listing = key; pending = ""
			more(substr($0, RLENGTH + 1))
		}
	}
}
END {
	if (inside) start()
	for (i = 1; i <= n_order; i++) printf "E\t%s\n", order[i]
	for (i = 1; i <= n_order; i++) printf "%s%s", named[order[i]], refused[order[i]]
}
' "$CATALOGUE" >"$work/catalogue"

if [ $# -gt 0 ]; then
	printf '%s\n' "$@" >"$work/names"
	awk -F '\t' '
		NR == FNR { if ($1 == "E") known[$2] = 1; next }
		!($0 in known) { unknown = unknown (unknown == "" ? "" : ", ") $0 }
		END {
			if (unknown != "") {
				print "connectors-drift: not in the catalogue: " unknown > "/dev/stderr"
				exit 1
			}
		}
	' "$work/catalogue" "$work/names"
else
	awk -F '\t' '$1 == "E" { print $2 }' "$work/catalogue" >"$work/names"
fi

# The `name` of each tool in the hub's JSON list of them, one per line.
tool_names() {
	awk '
	function fail(why) {
		print "connectors-drift: " ENVIRON["CONNECTOR"] ": " why > "/dev/stderr"
		failed = 1
		exit 1
	}
	function utf8(c) {
		if (c < 128) return sprintf("%c", c)
		if (c < 2048) return sprintf("%c%c", 192 + int(c / 64), 128 + c % 64)
		if (c < 65536) return sprintf("%c%c%c", 224 + int(c / 4096), 128 + int(c / 64) % 64, 128 + c % 64)
		return sprintf("%c%c%c%c", 240 + int(c / 262144), 128 + int(c / 4096) % 64, 128 + int(c / 64) % 64, 128 + c % 64)
	}
	function flush() { if (high) { text = text utf8(high); high = 0 } }
	function unit(u) {
		if (high && u >= 56320 && u < 57344) { text = text utf8(65536 + (high - 55296) * 1024 + (u - 56320)); high = 0; return }
		flush()
		if (u >= 55296 && u < 56320) high = u
		else text = text utf8(u)
	}
	# A string has ended: a key, or the value of the `name` of a tool.
	function ended() {
		flush()
		if (stack[depth] == "{" && wantkey[depth]) key[depth] = text
		else if (depth == 2 && stack[1] == "[" && stack[2] == "{" && key[2] == "name") { has = 1; tool = text }
	}
	{
		n = split($0 "\n", ch, "")
		for (i = 1; i <= n; i++) {
			c = ch[i]
			if (instring) {
				if (hexing) {
					digits = digits c
					if (length(digits) == 4) {
						u = 0
						for (k = 1; k <= 4; k++) u = u * 16 + index("0123456789abcdef", tolower(substr(digits, k, 1))) - 1
						hexing = 0
						unit(u)
					}
				} else if (escaped) {
					escaped = 0
					if (c == "u") { hexing = 1; digits = "" }
					else { flush(); text = text (c == "n" ? "\n" : c == "t" ? "\t" : c == "r" ? "\r" : c == "b" ? "\b" : c == "f" ? "\f" : c) }
				} else if (c == "\\") escaped = 1
				else if (c == "\"") { instring = 0; ended() }
				else { flush(); text = text c }
				continue
			}
			if (c == " " || c == "\t" || c == "\n" || c == "\r") continue
			if (!started) { started = 1; if (c != "[") fail("the hub did not answer with a list of tools") }
			if (c == "\"") { instring = 1; text = "" }
			else if (c == "[" || c == "{") {
				stack[++depth] = c
				if (c == "{") {
					wantkey[depth] = 1; key[depth] = ""
					if (depth == 2 && stack[1] == "[") { has = 0; tool = "" }
				}
			} else if (c == "]" || c == "}") {
				if (depth == 2 && c == "}" && stack[1] == "[") {
					if (!has) fail("a tool without a name")
					print tool
				}
				depth--
			} else if (c == ":") wantkey[depth] = 0
			else if (c == "," && stack[depth] == "{") { wantkey[depth] = 1; key[depth] = "" }
		}
	}
	END { if (!failed && !started) fail("the hub did not answer with a list of tools") }
	'
}

drift=0
while IFS= read -r name; do
	if ! "$MPH" app tools "$name" </dev/null >"$work/out" 2>"$work/err"; then
		why="$(awk '
			{ all = all (NR > 1 ? "\n" : "") $0 }
			END {
				sub(/^[ \t\n\r\f\v]+/, "", all)
				sub(/[ \t\n\r\f\v]+$/, "", all)
				if (all == "") all = "it failed"
				n = split(all, line, "\n")
				print line[n]
			}
		' "$work/err")"
		printf '%s: not checked: %s\n' "$name" "$why"
		continue
	fi
	CONNECTOR="$name" tool_names <"$work/out" >"$work/tools.raw" || exit 1
	sort "$work/tools.raw" >"$work/tools"
	# As the hub matches: whole names, any case, `*` for any run.
	awk -F '\t' -v name="$name" '
	function regex(p,   i, j, c, r, k, n, body) {
		r = ""; n = length(p)
		for (i = 1; i <= n; i++) {
			c = substr(p, i, 1)
			if (c == "*") r = r ".*"
			else if (c == "?") r = r "."
			else if (c == "[") {
				j = i + 1
				if (j <= n && substr(p, j, 1) == "!") j++
				if (j <= n && substr(p, j, 1) == "]") j++
				while (j <= n && substr(p, j, 1) != "]") j++
				if (j > n) { r = r "[[]"; continue }
				body = substr(p, i + 1, j - i - 1)
				gsub(/\\/, "\\\\", body)
				if (substr(body, 1, 1) == "!") body = "^" substr(body, 2)
				else if (substr(body, 1, 1) == "^") body = "\\" body
				r = r "[" body "]"
				i = j
			} else if (c == "\\") r = r "\\\\"
			else if (c == "^") r = r "\\^"
			else if (index(".$|()+{}]/", c)) r = r "[" c "]"
			else r = r c
		}
		return "^" r "$"
	}
	function matches(p, tool) { return tolower(tool) ~ regex(tolower(p)) }
	FILENAME == ARGV[1] {
		if ($2 != name) next
		if ($1 == "N") named[++n_named] = $3
		else if ($1 == "R") refused[++n_refused] = $3
		next
	}
	{ live[++n_live] = $0 }
	END {
		unnamed = ""
		for (t = 1; t <= n_live; t++) {
			hit = 0
			for (p = 1; p <= n_named && !hit; p++) if (matches(named[p], live[t])) hit = 1
			for (p = 1; p <= n_refused && !hit; p++) if (matches(refused[p], live[t])) hit = 1
			if (!hit) unnamed = unnamed (unnamed == "" ? "" : ", ") live[t]
		}
		gone = ""
		for (p = 1; p <= n_named; p++) {
			hit = 0
			for (t = 1; t <= n_live && !hit; t++) if (matches(named[p], live[t])) hit = 1
			if (!hit) gone = gone (gone == "" ? "" : ", ") named[p]
		}
		counted = (n_live + 0) " tool" (n_live == 1 ? "" : "s")
		if (unnamed == "" && gone == "") {
			print name ": matches the catalogue (" counted ")"
			exit 0
		}
		print name ": differs from the catalogue (" counted ")"
		if (unnamed != "") print "  listed, not in reads or outward: " unnamed
		if (gone != "") print "  in the catalogue, not listed: " gone
		exit 3
	}
	' "$work/catalogue" "$work/tools" || {
		status=$?
		[ "$status" -eq 3 ] || exit "$status"
		drift=1
	}
done <"$work/names"
exit "$drift"
