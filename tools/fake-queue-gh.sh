#!/usr/bin/env bash
# A stand-in for `gh` in the tests of the merge queue flow (test-worktree.sh,
# test-release.sh). It answers the calls tools/merge-queue.sh and
# tools/worktree.sh make, and plays GitHub's merge queue against a bare
# repository: a queued pull request is rebased onto main there, under new
# commit names as GitHub's rebase gives them, or removed from the queue.
#
#   FAKE_QUEUE          a directory for its state; every call is logged in calls
#   FAKE_QUEUE_REMOTE   the bare repository that stands for GitHub
#
# Files in FAKE_QUEUE steer it:
#   verdict       what the queue does with a queued pull request: `merge` (the
#                 default), `reject` (remove it, with a failed check), or
#                 `own-check` (a required check fails on the pull request
#                 itself, so it is never queued), `invalid` (remove it as an
#                 invalid merge commit until it has been closed and reopened)
#                 or `invalid-always` (whatever is done), or `merge-late`
#                 (merge, but report the removal from the queue as "merged"
#                 before main moves and before the pull request says so)
#   no-queue      when present, queueing fails as it does without a queue
#   keep-branch   when present, a merged branch is left on the remote
set -euo pipefail
state=${FAKE_QUEUE:?} remote=${FAKE_QUEUE_REMOTE:?}
mkdir -p "$state/prs"
printf '%s\n' "$*" >> "$state/calls"
area=${1:-} action=${2:-}
shift 2 || true
address=https://github.example/fixture/mash

head='' wanted=open title='' body='' number='' subject='' mutation=no
while [[ $# -gt 0 ]]; do
    case "$1" in
        --head) head=$2; shift 2 ;;
        --state) wanted=$2; shift 2 ;;
        --title) title=$2; shift 2 ;;
        --body) body=$2; shift 2 ;;
        -F) [[ $2 != number=* ]] || number=${2#number=}; shift 2 ;;
        -f)
            [[ $2 != id=* ]] || number=${2#id=}
            [[ $2 != query=*enqueuePullRequest* ]] || mutation=yes
            shift 2 ;;
        --repo | --base | --json | --jq | --limit) shift 2 ;;
        -*) shift ;;
        *) subject=$1; shift ;;
    esac
done
field() { cat "$state/prs/$1/$2" 2> /dev/null || true; }
row() {
    local IFS=$'\t' source
    source=$(field "$number" head)
    printf '%s\t%s\n' "$*" "${source:--}"
}

# GitHub's rebase merge: the branch's commits again on top of main, with
# GitHub as their committer, so none keeps its name.
merge() {
    local pr=$1 branch work
    branch=$(field "$pr" branch)
    work=$(mktemp -d "$state/merge.XXXXXX")
    git clone --quiet "$remote" "$work/clone" 2> /dev/null
    (
        cd "$work/clone"
        export GIT_COMMITTER_NAME=GitHub GIT_COMMITTER_EMAIL=noreply@github.example GIT_COMMITTER_DATE='2030-01-01T00:00:00Z'
        git checkout --quiet main
        # shellcheck disable=SC2046 # one argument per commit
        git cherry-pick --allow-empty $(git rev-list --reverse "main..origin/$branch") > /dev/null
        git push --quiet origin main
        [[ -e $state/keep-branch ]] || git push --quiet origin --delete "$branch"
        git rev-parse HEAD > "$state/prs/$pr/merged"
    ) > /dev/null 2>&1
    rm -rf "$work"
    echo merged > "$state/prs/$pr/status"
}

case "$area $action" in
    'repo view') echo fixture/mash ;;
    'pr list')
        for pr in "$state"/prs/*/; do
            [[ -d $pr ]] || continue
            pr=$(basename "$pr")
            [[ $(field "$pr" branch) == "$head" && $(field "$pr" status) == "$wanted" ]] || continue
            if [[ $wanted == merged ]]; then field "$pr" head; else echo "$pr $address/pull/$pr"; fi
        done ;;
    'pr create')
        pr=$(($(find "$state/prs" -mindepth 1 -maxdepth 1 -type d | wc -l) + 1))
        mkdir "$state/prs/$pr"
        echo "$head" > "$state/prs/$pr/branch"
        echo open > "$state/prs/$pr/status"
        printf '%s\n' "$title" > "$state/prs/$pr/title"
        printf '%s\n' "$body" > "$state/prs/$pr/body"
        echo "$address/pull/$pr" ;;
    # A pull request's id is its number here, and its address names it.
    'pr view') if [[ $* == *url* ]]; then echo "$address/pull/$subject"; else echo "$subject"; fi ;;
    'pr close') echo closed > "$state/prs/$subject/status" ;;
    'pr reopen')
        echo open > "$state/prs/$subject/status"
        touch "$state/prs/$subject/reopened" ;;
    'api graphql')
        removed=$(field "$number" removed)
        verdict=$(cat "$state/verdict" 2> /dev/null || echo merge)
        if [[ $mutation == yes ]]; then
            [[ ! -e $state/no-queue ]] || { echo 'gh: the base branch has no merge queue' >&2; exit 1; }
            [[ $verdict != own-check ]] || { echo 'gh: Pull request is not mergeable' >&2; exit 1; }
            git -C "$remote" rev-parse "refs/heads/$(field "$number" branch)" > "$state/prs/$number/head"
            echo 0 > "$state/prs/$number/looks"
            touch "$state/prs/$number/queued"
            # Each entry is later than every earlier removal, as on GitHub.
            entries=$(($(cat "$state/entries" 2> /dev/null || echo 0) + 1))
            echo "$entries" > "$state/entries"
            printf '2030-01-01T%02d:00:00Z\n' "$entries" > "$state/prs/$number/added"
            echo QUEUED
        elif [[ $(field "$number" status) == merged ]]; then
            row MERGED "$(field "$number" merged)" - - - - - - - - -
        elif [[ -e $state/prs/$number/queued ]]; then
            looks=$(($(field "$number" looks) + 1))
            echo "$looks" > "$state/prs/$number/looks"
            added=$(field "$number" added)
            invalid=no
            [[ $verdict != invalid-always && ( $verdict != invalid || -e $state/prs/$number/reopened ) ]] || invalid=yes
            if [[ $looks -lt 2 ]]; then
                row OPEN - AWAITING_CHECKS 1 "$(field "$number" head)" - - "$added" "${removed:--}" - -
            elif [[ $verdict == merge-late ]]; then
                # First the removal alone; at the next look main moves while
                # the pull request still reads as open.
                removed=${added/:00:00Z/:30:00Z}
                [[ ! -e $state/prs/$number/announced ]] || merge "$number"
                touch "$state/prs/$number/announced"
                row OPEN - - - - - - "$added" "$removed" "$(field "$number" head)" MERGED
            elif [[ $verdict == reject || $invalid == yes ]]; then
                rm "$state/prs/$number/queued"
                removed=${added/:00:00Z/:30:00Z}
                echo "$removed" > "$state/prs/$number/removed"
                why=FAILED_CHECKS
                [[ $invalid == no ]] || why=invalid_merge_commit
                row OPEN - - - - - - "$added" "$removed" "$(field "$number" head)" "$why"
            else
                merge "$number"
                row MERGED "$(field "$number" merged)" - - - - - - - - -
            fi
        elif [[ $verdict == own-check ]]; then
            row OPEN - - - - - "ci / required  $address/runs/7" - "${removed:--}" - -
        else
            row OPEN - - - - - - - "${removed:--}" - -
        fi ;;
    'api repos/'*) echo "  ci / required  $address/runs/9" ;;
    *) echo "unexpected gh $area $action" >&2; exit 2 ;;
esac
