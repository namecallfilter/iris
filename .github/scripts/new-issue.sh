#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat <<'EOF' >&2
Usage:
  bash .github/scripts/new-issue.sh \
    --title "feat(browse): ..." \
    --type bug|feature|perf|docs|chore \
    --area area1[,area2] \
    (--milestone "Milestone Title" | --backlog) \
    (--body-file path.md | --body "## Problem ...") \
    [--meta regression|api29] \
    [--project <project-number>]

Valid areas:
  auth, api, android, browse, navigation, settings, player, chat, ui,
  accessibility, ci

Body must include:
  - "## Problem" (or "## Scope")
  - "## Acceptance Criteria" (or "## Reproduction")
EOF
	exit 2
}

title=""
type=""
areas=""
metas=""
milestone=""
backlog=false
body=""
body_file=""
project=""

while [[ $# -gt 0 ]]; do
	case "$1" in
		--title) title="${2:-}"; shift 2 ;;
		--type) type="${2:-}"; shift 2 ;;
		--area) areas="${2:-}"; shift 2 ;;
		--meta) metas="${2:-}"; shift 2 ;;
		--milestone) milestone="${2:-}"; shift 2 ;;
		--backlog) backlog=true; shift ;;
		--body) body="${2:-}"; shift 2 ;;
		--body-file) body_file="${2:-}"; shift 2 ;;
		--project) project="${2:-}"; shift 2 ;;
		-h|--help) usage ;;
		*) echo "error: unknown flag $1" >&2; usage ;;
	esac
done

[[ -n "$title" ]] || { echo "error: --title is required" >&2; usage; }
if ! [[ "$title" =~ ^(feat|fix|perf|docs|test|refactor|ci|build|chore|a11y)(\([a-z0-9_-]+\))?:\ .+ ]]; then
	echo "error: --title must use conventional format, e.g. 'feat(chat): ...' or 'fix(player): ...'" >&2
	exit 1
fi

case "$type" in
	bug|feature|perf|docs|chore) ;;
	*) echo "error: --type must be one of: bug, feature, perf, docs, chore" >&2; exit 1 ;;
esac

labels=("type:$type")

if [[ -n "$areas" ]]; then
	IFS=',' read -ra area_list <<<"$areas"
	for a in "${area_list[@]}"; do
		a="${a#area:}"
		case "$a" in
			auth|api|android|browse|navigation|settings|player|chat|ui|accessibility|ci)
				labels+=("area:$a")
				;;
			*)
				echo "error: invalid --area '$a'" >&2
				exit 1
				;;
		esac
	done
elif [[ "$type" != "docs" ]]; then
	echo "error: --area is required for non-docs issues" >&2
	exit 1
fi

if [[ -n "$metas" ]]; then
	IFS=',' read -ra meta_list <<<"$metas"
	for m in "${meta_list[@]}"; do
		m="${m#meta:}"
		case "$m" in
			regression|api29) labels+=("meta:$m") ;;
			*) echo "error: invalid --meta '$m' (expected regression or api29)" >&2; exit 1 ;;
		esac
	done
fi

if [[ -z "$milestone" && "$backlog" == false ]] || [[ -n "$milestone" && "$backlog" == true ]]; then
	echo "error: pass either --milestone '<name>' or --backlog" >&2
	exit 1
fi

if [[ -n "$body_file" ]]; then
	[[ -f "$body_file" ]] || { echo "error: body file not found: $body_file" >&2; exit 1; }
	body=$(<"$body_file")
fi
[[ -n "${body// /}" ]] || { echo "error: --body or --body-file is required" >&2; exit 1; }

if ! grep -qE '^## (Problem|Scope)\b' <<<"$body"; then
	echo "error: body must contain a '## Problem' or '## Scope' section" >&2
	exit 1
fi
if ! grep -qE '^## (Acceptance Criteria|Reproduction)' <<<"$body"; then
	echo "error: body must contain a '## Acceptance Criteria' or '## Reproduction' section" >&2
	exit 1
fi

cmd=(gh issue create --title "$title" --body "$body")
for l in "${labels[@]}"; do
	cmd+=(--label "$l")
done
if [[ -n "$milestone" ]]; then
	cmd+=(--milestone "$milestone")
fi

issue_url=$("${cmd[@]}")
echo "$issue_url"

if [[ -n "$project" ]]; then
	owner=$(gh repo view --json owner --jq .owner.login)
	if ! gh project item-add "$project" --owner "$owner" --url "$issue_url" >/dev/null 2>&1; then
		echo "warning: could not add $issue_url to project #$project (run 'gh auth refresh -s project' to grant scope)" >&2
	fi
fi
