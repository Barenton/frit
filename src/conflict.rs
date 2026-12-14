//! Files that a Git merge left with both sides in them.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The branch that was checked out. During a rebase, the branch rebased onto.
    Ours,
    /// The branch merged in. During a rebase, the commit being replayed.
    Theirs,
}

impl Side {
    pub fn from_name(name: &str) -> Option<Side> {
        match name {
            "ours" => Some(Side::Ours),
            "theirs" => Some(Side::Theirs),
            _ => None,
        }
    }
}

enum Region {
    Common,
    Ours,
    Base,
    Theirs,
}

/// The two sides of a file with conflict markers, ours first, each as the whole file that
/// side had. `None` for a file without a complete conflict. The common ancestor that the
/// `diff3` style adds is left out.
pub fn sides(text: &str) -> Option<(String, String)> {
    let mut ours = String::new();
    let mut theirs = String::new();
    let mut region = Region::Common;
    let mut conflicts = 0;
    for line in text.split_inclusive('\n') {
        let marker = |marker: &str| {
            line.strip_prefix(marker)
                .is_some_and(|rest| rest.starts_with([' ', '\n']) || rest.is_empty())
        };
        match region {
            Region::Common if marker("<<<<<<<") => region = Region::Ours,
            Region::Common => {
                ours.push_str(line);
                theirs.push_str(line);
            }
            Region::Ours if marker("|||||||") => region = Region::Base,
            Region::Ours | Region::Base if marker("=======") => region = Region::Theirs,
            Region::Ours => ours.push_str(line),
            Region::Base => {}
            Region::Theirs if marker(">>>>>>>") => {
                region = Region::Common;
                conflicts += 1;
            }
            Region::Theirs => theirs.push_str(line),
        }
    }
    (conflicts > 0 && matches!(region, Region::Common)).then_some((ours, theirs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_a_whole_conflict_has_no_sides() {
        assert_eq!(sides("a\nb\n"), None);
        assert_eq!(sides("a\n<<<<<<< HEAD\nb\n=======\nc\n"), None);
        // A line of equals signs is not a marker outside a conflict.
        assert_eq!(sides("a\n=======\nb\n"), None);
    }

    #[test]
    fn each_side_is_the_whole_file() {
        let text = "top\n<<<<<<< HEAD\nours 1\n=======\ntheirs 1\ntheirs 2\n>>>>>>> branch\nmiddle\n<<<<<<< HEAD\n||||||| base\nwas\n=======\ntheirs 3\n>>>>>>> branch\nend\n";
        let (ours, theirs) = sides(text).unwrap();
        assert_eq!(ours, "top\nours 1\nmiddle\nend\n");
        assert_eq!(theirs, "top\ntheirs 1\ntheirs 2\nmiddle\ntheirs 3\nend\n");
    }
}
