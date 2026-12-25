#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verifier::external)]
mod io;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Report,
    Profile,
    Tree,
    Confirm(Vec<u8>),
    Status(Vec<u8>),
    Sdk(Vec<u8>),
    Hash(Vec<u8>),
    Make(Option<Vec<u8>>),
    Issue(bool),
    Receipt,
    Export,
    Exit(i32),
}

use Step::*;

#[cfg_attr(verus_keep_ghost, verus_spec(step => ensures step == Report))]
fn first() -> Step {
    Report
}

// Confirm the complete listing using Git's root-relative, NUL-delimited form.
// The selected paths are fixed ASCII names without quoting or escapes.
#[cfg(verus_keep_ghost)]
verus! {
spec fn confirmed(tree: Seq<u8>, raw: Seq<u8>) -> bool {
    (tree.len() > 0 && tree.len() == raw.len() && tree[tree.len()-1] == 10 &&
        forall |i:int| 0 <= i < tree.len() ==>
            (if #[trigger] tree[i] == 10 {raw[i] == 0} else {raw[i] == tree[i]}))
}
}

#[cfg(verus_keep_ghost)]
verus! {
spec fn record(line: Seq<u8>, hash: bool) -> bool {
    (line.len() >= 2 && line[line.len()-1] == 10 &&
        (if hash { line.len() == 41 || line.len() == 65 }
         else { 48 <= line[0] <= 57 }) &&
        forall |i:int| 0 <= i < line.len()-1 ==>
          (if hash {48 <= #[trigger] line[i] <= 57 || 97 <= line[i] <= 102}
           else {33 <= line[i] <= 126}))
}
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == confirmed(tree@, raw@),
))]
fn confirms(tree: &[u8], raw: &[u8]) -> bool {
    if tree.is_empty() || tree.len() != raw.len() || tree[tree.len() - 1] != 10 {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= tree.len(), tree.len() == raw.len(),
            forall |j:int| 0 <= j < i ==>
                (if #[trigger] tree@[j] == 10 {raw@[j] == 0} else {raw@[j] == tree@[j]}),
        decreases tree.len() - i,
    ))]
    while i < tree.len() {
        let expected = if tree[i] == 10 { 0 } else { tree[i] };
        if raw[i] != expected {
            return false;
        }
        i += 1;
    }
    true
}

// Validate the exact stdout records before stripping the hash terminator.
#[cfg_attr(verus_keep_ghost, verus_spec(ok => ensures
    ok == record(line@, hash),
))]
fn valid_line(line: &[u8], hash: bool) -> bool {
    if line.len() < 2 || line[line.len() - 1] != 10 {
        return false;
    }
    if hash {
        if line.len() != 41 && line.len() != 65 {
            return false;
        }
    } else if line[0] < 48 || line[0] > 57 {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i < line.len(),
            forall |j:int| 0 <= j < i ==>
               (if hash {48 <= #[trigger] line@[j] <= 57 || 97 <= line@[j] <= 102}
                else {33 <= line@[j] <= 126}),
        decreases line.len() - i,
    ))]
    while i < line.len() - 1 {
        let b = line[i];
        let valid = if hash {
            (48 <= b && b <= 57) || (97 <= b && b <= 102)
        } else {
            33 <= b && b <= 126
        };
        if !valid {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg_attr(verus_keep_ghost, verus_spec(input => ensures input@ == tree@ + sdk@))]
fn hash_input(mut tree: Vec<u8>, sdk: &[u8]) -> Vec<u8> {
    tree.extend_from_slice(sdk);
    tree
}

// Each request carries the bytes admitted by its predecessor. Only a successful
// hash can supply Make with a key, and only a cached issue can request a receipt.
#[cfg_attr(verus_keep_ghost, verus_spec(next => ensures
    code != 0 ==> next == Exit(code),
    code == 0 ==> match step {
        Report => next == Profile,
        Profile => next == (if !profile { Exit(1) } else if cache { Tree } else { Make(None) }),
        Tree => next == (if data.len() > 0 {Confirm(data)} else {Exit(1)}),
        Confirm(tree) => next == (if confirmed(tree@, data@) {Status(tree)} else {Exit(1)}),
        Status(tree) => next == (if data.len() == 0 {Sdk(tree)} else {Exit(1)}),
        Sdk(tree) => if record(data@, false) {
            match next {Hash(input) => input@ == tree@ + data@, _ => false}
        } else {next == Exit(1)},
        Hash(_) => if record(data@, true) {
            match next {Make(Some(key)) => key@ == data@.drop_last(), _ => false}
        } else {next == Exit(1)},
        Make(key) => next == Issue(key.is_some()),
        Issue(cached) => next == (if cached {Receipt} else {Exit(0)}),
        Receipt => next == (if data.len() > 0 && output {Export} else {Exit(0)}),
        Export => next == Exit(0),
        Exit(c) => next == Exit(c),
    },
))]
fn advance(
    step: Step,
    code: i32,
    mut data: Vec<u8>,
    profile: bool,
    cache: bool,
    output: bool,
) -> Step {
    if code != 0 {
        return Exit(code);
    }
    match step {
        Report => Profile,
        Profile if !profile => Exit(1),
        Profile if cache => Tree,
        Profile => Make(None),
        Tree if !data.is_empty() => Confirm(data),
        Confirm(tree) if confirms(&tree, &data) => Status(tree),
        Status(tree) if data.is_empty() => Sdk(tree),
        Sdk(tree) if valid_line(&data, false) => Hash(hash_input(tree, &data)),
        Hash(_) if valid_line(&data, true) => {
            data.pop();
            Make(Some(data))
        }
        Make(key) => Issue(key.is_some()),
        Issue(true) => Receipt,
        Receipt if !data.is_empty() && output => Export,
        Receipt | Issue(false) | Export => Exit(0),
        Exit(c) => Exit(c),
        _ => Exit(1),
    }
}

#[cfg_attr(verus_keep_ghost, verifier::external)]
// verus-boundary 1bb2155fe8c3b357b38c36474477d6938627e1dcaeb880b4a2b2d2643bcb7d08 Report operating system errors and return the driver status to the caller.
fn main() {
    std::process::exit(io::run().unwrap_or_else(|error| {
        eprintln!("Truth build: {error}");
        1
    }));
}
