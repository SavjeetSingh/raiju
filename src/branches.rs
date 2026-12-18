//! Git branches, and the copy of the project that is online: pull, push and switch. Each
//! of them is done in full or not at all, and none of them throws commits or files away.

use std::path::Path;

use crate::git::run;

#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub name: String,
    /// Where it is, when it is online but not on this computer yet.
    pub remote: Option<String>,
    pub current: bool,
}

/// Every branch, with the one that was used last in front.
pub fn list(folder: &Path) -> Result<Vec<Branch>, String> {
    let arguments = [
        "for-each-ref",
        "--sort=-committerdate",
        "--format=%(HEAD)%(refname) %(symref)",
        "refs/heads",
        "refs/remotes",
    ];
    let text = run(folder, &arguments, "")?;
    let remotes = run(folder, &["remote"], "")?;
    Ok(read_list(&text, &remotes))
}

fn read_list(text: &str, remotes: &str) -> Vec<Branch> {
    let mut here = Vec::new();
    let mut online = Vec::new();
    for line in text.lines() {
        // The first letter is a star for the current branch, and a space for others.
        let (Some(mark), Some(rest)) = (line.get(..1), line.get(1..)) else {
            continue;
        };
        let (name, points_to) = rest.split_once(' ').unwrap_or((rest, ""));
        if let Some(name) = name.strip_prefix("refs/heads/") {
            here.push(branch(name, None, mark == "*"));
        } else if let Some(name) = name.strip_prefix("refs/remotes/")
            && points_to.is_empty()
        {
            online.push(name);
        }
    }
    for full in online {
        // The name of a remote can have a `/` in it too.
        let remote = remotes
            .lines()
            .filter(|remote| {
                full.strip_prefix(remote)
                    .is_some_and(|it| it.starts_with('/'))
            })
            .max_by_key(|remote| remote.len());
        let Some(remote) = remote else { continue };
        let name = &full[remote.len() + 1..];
        if !here.iter().any(|it| it.remote.is_none() && it.name == name) {
            here.push(branch(name, Some(remote), false));
        }
    }
    here
}

fn branch(name: &str, remote: Option<&str>, current: bool) -> Branch {
    Branch {
        name: name.into(),
        remote: remote.map(Into::into),
        current,
    }
}

/// Goes to a branch. Files that aren't committed come along, and Git refuses when they
/// would be overwritten.
pub fn switch(folder: &Path, to: &Branch) -> Result<String, String> {
    let mut arguments = vec!["switch", "--quiet", "--no-overwrite-ignore"];
    let start;
    if let Some(remote) = &to.remote {
        start = format!("{remote}/{}", to.name);
        arguments.extend(["--track", "-c", &to.name, &start]);
    } else {
        arguments.extend(["--no-guess", &to.name]);
    }
    run(folder, &arguments, "").map_err(|error| explain(&error))?;
    Ok(format!("Now on {}", to.name))
}

/// Makes a branch that starts here, and goes to it.
pub fn create(folder: &Path, name: &str) -> Result<String, String> {
    run(folder, &["switch", "--quiet", "--no-track", "-c", name], "").map_err(
        |error| match error.contains("not a valid branch name") {
            true => format!("A branch can't be called “{name}”"),
            false => explain(&error),
        },
    )?;
    Ok(format!("Now on the new branch {name}"))
}

/// Sends the commits of this branch to the branch with the same name online.
pub fn push(folder: &Path) -> Result<String, String> {
    let name = current(folder)?;
    if run(folder, &["rev-parse", "--quiet", "--verify", "HEAD"], "").is_err() {
        return Err("Nothing is committed yet".into());
    }
    let remote = remote_of(folder, &name)?;
    let there = format!("refs/remotes/{remote}/{name}..HEAD");
    let new = count(folder, &there);
    if new == Some(0) {
        return Ok("Nothing new to push".into());
    }
    let what = format!("refs/heads/{name}:refs/heads/{name}");
    let arguments = ["push", "--quiet", "--set-upstream", "--", &remote, &what];
    run(folder, &arguments, "").map_err(|error| {
        match error.contains("fetch first") || error.contains("non-fast-forward") {
            true => "There are newer commits online. Pull first, then push".into(),
            false => explain(&error),
        }
    })?;
    Ok(match new {
        Some(new) => format!("Pushed {}", commits(new)),
        None => format!("{name} is online now"),
    })
}

/// Gets the new commits of this branch and brings them together with the ones made here.
/// When that can't be done without the user, nothing changes.
pub fn pull(folder: &Path) -> Result<String, String> {
    let name = current(folder)?;
    if merging(folder) {
        return Err("A merge isn't finished yet. Finish it in the terminal first".into());
    }
    let remote = remote_of(folder, &name)?;
    let not_online = || format!("{name} isn't online yet. Push it first");
    if setting(folder, &format!("branch.{name}.merge")).is_none() {
        return Err(not_online());
    }
    run(folder, &["fetch", "--quiet", "--", &remote], "").map_err(|error| explain(&error))?;
    let new = count(folder, "HEAD..@{upstream}").ok_or_else(not_online)?;
    if new == 0 {
        return Ok("Nothing new to pull".into());
    }
    let arguments = [
        "merge",
        "--quiet",
        "--no-edit",
        "--ff",
        "--commit",
        "--no-squash",
        "--no-autostash",
        "--no-overwrite-ignore",
        "@{upstream}",
    ];
    let Err(error) = run(folder, &arguments, "") else {
        return Ok(format!("Pulled {}", commits(new)));
    };
    if !merging(folder) {
        return Err(explain(&error));
    }
    let both = ["diff", "--name-only", "--diff-filter=U", "-z"];
    let both = run(folder, &both, "").unwrap_or_default();
    let both: Vec<&str> = both.split('\0').filter(|it| !it.is_empty()).collect();
    if let Err(error) = run(folder, &["merge", "--abort"], "") {
        return Err(format!(
            "The pull stopped halfway, and Git couldn't undo it: {}",
            explain(&error)
        ));
    }
    if both.is_empty() {
        return Err(explain(&error));
    }
    Err(format!(
        "The same lines changed here and online, in {}. Nothing was pulled. To choose between \
         them, run git pull --no-rebase in the terminal",
        both.join(", ")
    ))
}

fn current(folder: &Path) -> Result<String, String> {
    let name = run(folder, &["symbolic-ref", "--quiet", "--short", "HEAD"], "");
    match name {
        Ok(name) => Ok(name.trim().into()),
        Err(error) if error.contains("not a git repository") => Err(explain(&error)),
        Err(_) => Err("You aren't on a branch. Switch to one first".into()),
    }
}

/// Where the branch belongs online. A new one goes to the usual place.
fn remote_of(folder: &Path, branch: &str) -> Result<String, String> {
    let own = setting(folder, &format!("branch.{branch}.remote"));
    // A dot is this computer.
    if let Some(own) = own.filter(|it| it != ".") {
        return Ok(own);
    }
    let all = run(folder, &["remote"], "")?;
    let first = all.lines().find(|it| *it == "origin");
    let first = first.or_else(|| all.lines().next());
    first.map(Into::into).ok_or_else(|| {
        "This project has no place online yet. Make an empty repository on GitHub, then run \
         git remote add origin <its address> in the terminal"
            .into()
    })
}

fn setting(folder: &Path, name: &str) -> Option<String> {
    let value = run(folder, &["config", "--get", name], "").ok()?;
    Some(value.trim().to_string()).filter(|it| !it.is_empty())
}

fn merging(folder: &Path) -> bool {
    let asked = ["rev-parse", "--quiet", "--verify", "MERGE_HEAD"];
    run(folder, &asked, "").is_ok()
}

fn count(folder: &Path, range: &str) -> Option<usize> {
    let number = run(folder, &["rev-list", "--count", range, "--"], "").ok()?;
    number.trim().parse().ok()
}

fn commits(number: usize) -> String {
    crate::app::count_of(number, "commit")
}

/// Git's complaint without its advice, which is about commands that the user didn't type.
fn explain(error: &str) -> String {
    // Git puts a tab before each file.
    let files: Vec<&str> = error
        .lines()
        .filter_map(|it| it.strip_prefix('\t'))
        .collect();
    if error.contains("would be overwritten") && !files.is_empty() {
        let files = files.join(", ");
        return match error.contains("untracked") {
            true => format!("This would overwrite {files}. Move or commit it first"),
            false => format!("Commit your changes first, as this would overwrite {files}"),
        };
    }
    if error.contains("Could not resolve host") {
        return "Can't get online. Check your internet connection".into();
    }
    let lines = error.lines().map(str::trim);
    let lines = lines.filter(|it| !it.is_empty() && !it.starts_with("hint:"));
    let strip = |line: &str| {
        let line = line.strip_prefix("fatal: ").unwrap_or(line);
        line.strip_prefix("error: ").unwrap_or(line).to_string()
    };
    lines.map(strip).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_branches() {
        let text = "*refs/heads/main \n refs/heads/a/b \n refs/remotes/origin/HEAD \
                    refs/remotes/origin/main\n refs/remotes/origin/main \n \
                    refs/remotes/origin/a/c \n refs/remotes/my/fork/d \n";
        let found = read_list(text, "my\nmy/fork\norigin\n");
        let expected = [
            branch("main", None, true),
            branch("a/b", None, false),
            branch("a/c", Some("origin"), false),
            branch("d", Some("my/fork"), false),
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn complaints_are_short() {
        let error = "error: Your local changes to the following files would be overwritten by \
                     merge:\n\ta.txt\n\tb.txt\nPlease commit your changes.\nAborting";
        assert_eq!(
            explain(error),
            "Commit your changes first, as this would overwrite a.txt, b.txt"
        );
        assert_eq!(explain("fatal: no\nhint: try this"), "no");
    }
}
