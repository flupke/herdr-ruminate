use std::fs;
use std::path::Path;

pub(super) const MANIFEST: &str = "workspace.blood";

/// The outermost workspace that lists the nearest package, else that package: `blood lsp`
/// answers nothing about a package its workspace does not list.
pub(super) fn package_root<'a>(
    mut folders: impl Iterator<Item = &'a Path> + Clone,
) -> Option<&'a Path> {
    let outward = folders.clone();
    let package = folders.find(|folder| folder.join("package.blood").is_file())?;
    outward
        .filter(|folder| lists(folder, package))
        .last()
        .or(Some(package))
}

fn lists(workspace: &Path, package: &Path) -> bool {
    fs::read_to_string(workspace.join(MANIFEST)).is_ok_and(|manifest| {
        members(&manifest)
            .iter()
            .any(|member| matches(&workspace.join(member), package))
    })
}

fn members(manifest: &str) -> Vec<String> {
    let code: String = manifest
        .lines()
        .filter_map(|line| line.split("//").next())
        .collect();
    let list = code
        .match_indices("members")
        .find_map(|(start, name)| code[start + name.len()..].trim_start().strip_prefix(':'))
        .and_then(|value| value.split_once('['))
        .and_then(|(_, rest)| rest.split_once(']'))
        .map_or("", |(list, _)| list);
    list.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

fn matches(member: &Path, package: &Path) -> bool {
    let Some(parent) = member.parent() else {
        return member == package;
    };
    if member.ends_with("**") {
        package != parent && package.starts_with(parent)
    } else if member.ends_with("*") {
        package.parent() == Some(parent)
    } else {
        member == package
    }
}
