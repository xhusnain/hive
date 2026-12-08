use crate::files::{
    FEEDBACK_FILE, LEAD_BRIEF, MERGE_BRIEF, MERGE_FILE, PLAN_FILE, RESULT_FILE, REVIEW_BRIEF,
    REVIEW_FILE, TASK_FILE, handoff_relative,
};
use crate::run::{Run, Task};

pub fn lead_launch() -> String {
    format!(
        "You are the lead of a Hive agent team. Read {} and follow it.",
        handoff_relative(LEAD_BRIEF)
    )
}

pub fn worker_launch() -> String {
    format!(
        "You are a worker in a Hive agent team. Read {} and follow it.",
        handoff_relative(TASK_FILE)
    )
}

pub fn reviewer_launch() -> String {
    format!(
        "You are the reviewer in a Hive agent team. Read {} and follow it.",
        handoff_relative(REVIEW_BRIEF)
    )
}

pub fn merge_launch() -> String {
    format!(
        "You are the lead of a Hive agent team. Read {} and follow it.",
        handoff_relative(MERGE_BRIEF)
    )
}

pub fn lead_brief(run: &Run) -> String {
    let max = run.team.workers.len();
    let plan = handoff_relative(PLAN_FILE);
    format!(
        "# Lead brief

You lead a team of {max} worker agent{s} in this repository. Your job now is to plan, not to code.

## The task

{task}

## What to do

1. Read enough of the repository to understand where the task touches the code.
2. Split the task into at most {max} part{s}. Each part goes to a different worker, who works alone in a separate copy of the repository on its own branch. The branches are merged at the end, so:
   - make every part useful on its own and doable without waiting for another part;
   - give parts different files or areas wherever you can, so the merges don't conflict;
   - use fewer parts when the task is small. One part is fine.
3. For each part write a short title and clear details: what to change, which files, and how the worker can check that it works.
4. Write the plan to `{plan}` as JSON in exactly this shape:

```json
{{\"tasks\": [{{\"title\": \"Short title\", \"details\": \"What to do, where, and how to check it\"}}]}}
```

Do not change any other file. When the file is written, say that the plan is ready and stop. Hive starts the workers. Later Hive may ask you, here, to resolve merge conflicts between the parts.
",
        s = if max == 1 { "" } else { "s" },
        task = run.task.trim(),
    )
}

pub fn task_brief(run: &Run, task: &Task) -> String {
    let others: Vec<String> = run
        .tasks
        .iter()
        .filter(|t| t.n != task.n)
        .map(|t| format!("- Part {}: {}", t.n, t.title))
        .collect();
    let others = if others.is_empty() {
        String::new()
    } else {
        format!(
            "\n## What the other workers do\n\nDon't do their parts.\n\n{}\n",
            others.join("\n")
        )
    };
    format!(
        "# Part {n}: {title}

You are one worker in a team. The whole team's task is:

> {team_task}

## Your part

{details}
{others}
## How to work

- You are in your own copy of the repository, on branch `{branch}`. Change only what your part needs.
- Check your work (build, tests, or running it) before you finish.
- Commit your changes on this branch with a clear message. If your sandbox doesn't let you commit, leave the changes in place; Hive commits them for you.
- When you are done, write a short summary to `{result}`: what you changed, how you checked it, and anything the reviewer should know. Hive watches for this file.
- If a reviewer asks for changes later, Hive tells you here. Fix them, commit, and write `{result}` again.
",
        n = task.n,
        title = task.title,
        team_task = run.task.trim().replace('\n', "\n> "),
        details = if task.details.trim().is_empty() {
            task.title.as_str()
        } else {
            task.details.trim()
        },
        branch = task.branch,
        result = handoff_relative(RESULT_FILE),
    )
}

pub fn review_brief(run: &Run, task: &Task, result: &str) -> String {
    format!(
        "# Review part {n}: {title}

You review one worker's part of a team task. Do not change any code.

The whole team's task:

> {team_task}

The part you review:

{details}

## The worker's summary

{result}

## What to do

1. See the changes with `git diff {base}` and read the changed files.
2. Check that the part is done, correct, and doesn't break anything. Run the tests or build if that helps.
3. Write your verdict to `{review}`. The first line must be exactly `APPROVED` or `CHANGES REQUESTED`. Below it, give your reasons; for changes, list exactly what to fix.

Hive watches for this file. When it is written, you are done.
",
        n = task.n,
        title = task.title,
        team_task = run.task.trim().replace('\n', "\n> "),
        details = if task.details.trim().is_empty() {
            task.title.as_str()
        } else {
            task.details.trim()
        },
        result = if result.trim().is_empty() {
            "(The worker left no summary.)"
        } else {
            result.trim()
        },
        base = run.base_sha,
        review = handoff_relative(REVIEW_FILE),
    )
}

pub fn changes_message() -> String {
    format!(
        "The reviewer asked for changes. Read {}, make the changes, commit them, then write {} again.",
        handoff_relative(FEEDBACK_FILE),
        handoff_relative(RESULT_FILE)
    )
}

pub fn feedback(review: &str, from_user: bool) -> String {
    let who = if from_user {
        "You (the user)"
    } else {
        "The reviewer"
    };
    format!(
        "# Changes requested\n\n{who} asked for these changes:\n\n{}\n",
        review.trim()
    )
}

pub fn user_review(note: &str) -> String {
    format!("CHANGES REQUESTED\n\n{}\n", note.trim())
}

pub fn nudge_plan(error: &str) -> String {
    format!(
        "Hive could not read your plan: {error}. Write {} again, as JSON in the shape given in {}.",
        handoff_relative(PLAN_FILE),
        handoff_relative(LEAD_BRIEF)
    )
}

pub fn merge_brief(run: &Run, task: &Task, integration_branch: &str) -> String {
    format!(
        "# Resolve a merge conflict

Your team's approved parts are being merged on branch `{integration_branch}`, in this folder. Merging part {n} ({title}, branch `{branch}`) stopped on conflicts.

The whole team's task:

> {team_task}

## What to do

1. Run `git status` to see the conflicting files. If no merge is in progress, start it again with `git merge --no-ff {branch}`.
2. Resolve each conflict so that both the earlier parts and part {n} keep working. Don't drop either side's intent.
3. Build or test if you can.
4. `git add` the resolved files and finish the merge with `git commit --no-edit`.
5. Write a one-line note to `{merge}` saying what you resolved. Hive watches for this file.
",
        n = task.n,
        title = task.title,
        branch = task.branch,
        team_task = run.task.trim().replace('\n', "\n> "),
        merge = handoff_relative(MERGE_FILE),
    )
}

pub fn merge_retry_message() -> String {
    format!(
        "The merge is not finished yet: there are still conflicts or the merge isn't committed. Resolve them, commit, then write {} again.",
        handoff_relative(MERGE_FILE)
    )
}

#[cfg(test)]
#[path = "prompts_tests.rs"]
mod tests;
