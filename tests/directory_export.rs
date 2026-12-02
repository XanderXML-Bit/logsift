use flate2::{Compression, write::GzEncoder};
use std::{fs, io::Write, path::Path, process::Command};
use tempfile::tempdir;

const LEFT: &[u8] = b" \t{\"id\":\"A1\", \"level\":50, \"msg\":\"read failed\"} \r\n";
const RIGHT: &[u8] = b" \t{\"id\":\"B1\", \"level\":50, \"msg\":\"read failed\"} \r\n";
const MEMBER_1: &[u8] = b"{\"id\":\"G1\",\t\"level\":50,\"msg\":\"retry failed\"}\n";
const MEMBER_2: &[u8] = b"{ \"id\":\"G2\",\"level\":50,\"msg\":\"write failed\" } \n";
const TAIL: &[u8] = b"{\"id\":\"Z1\", \"level\":50, \"msg\":\"flush failed\"}\t ";
const REJECTED: &[u8] = b"{\"id\":\"I1\",\"level\":30,\"msg\":\"read started\"}\n";

// The export uses sorted, deduplicated paths.
const PATHS: [&str; 5] = [
    "logs/a/rack/service.log",
    "logs/b/service.log",
    "logs/mixed.log.gz",
    "logs/quiet.log",
    "logs/z.log",
];
type Ledger = [(&'static str, &'static [u8]); 5];
const SORTED: Ledger = [
    (PATHS[0], LEFT),
    (PATHS[1], RIGHT),
    ("logs/mixed.log.gz (member 1)", MEMBER_1),
    ("logs/mixed.log.gz (member 2)", MEMBER_2),
    (PATHS[4], TAIL),
];

fn gzip_member(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn populate(root: &Path, order: [usize; 5]) {
    let compressed = [gzip_member(MEMBER_1), gzip_member(MEMBER_2)].concat();
    let left = [REJECTED, LEFT].concat();
    let payloads = [left.as_slice(), RIGHT, &compressed, b"", TAIL];
    for index in order {
        let path = root.join(PATHS[index]);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, payloads[index]).unwrap_or_else(|error| {
            panic!("write {}: {error}", path.display());
        });
    }
}

fn assert_export(root: &Path, inputs: &[&str], ledger: &Ledger) {
    let output = Command::new(env!("CARGO_BIN_EXE_logsift"))
        .current_dir(root)
        .args(["filter", "--level", "error"])
        .args(inputs)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{inputs:?}: {output:?}");
    assert!(output.stderr.is_empty(), "{inputs:?}: {output:?}");

    let expected: Vec<u8> = ledger
        .iter()
        .flat_map(|(_, bytes)| bytes.iter().copied())
        .collect();
    let actual = output.stdout;
    if expected != actual {
        let offset = expected
            .iter()
            .zip(&actual)
            .position(|(want, got)| want != got)
            .unwrap_or(expected.len().min(actual.len()));
        let mut start = 0;
        let mut source = "end of export";
        for (path, bytes) in ledger {
            if offset < start + bytes.len() {
                source = path;
                break;
            }
            start += bytes.len();
        }
        panic!(
            "{inputs:?}: export mismatch at byte {offset} ({source}, record byte {}): \
             expected {:?}, got {:?}; expected length {}, got {}",
            offset - start,
            expected.get(offset),
            actual.get(offset),
            expected.len(),
            actual.len(),
        );
    }
}

#[test]
fn directory_and_sorted_explicit_inputs_match_the_byte_ledger() {
    for order in [[4, 1, 3, 0, 2], [2, 0, 4, 3, 1]] {
        let root = tempdir().unwrap();
        populate(root.path(), order);
        assert_export(root.path(), &["logs"], &SORTED);
        assert_export(root.path(), &PATHS, &SORTED);
    }
}

#[test]
fn reversed_explicit_inputs_are_sorted_and_deduplicated() {
    let mut reversed = PATHS;
    reversed.reverse();
    let mut repeated = reversed.to_vec();
    repeated.push(PATHS[0]);
    for order in [[4, 1, 3, 0, 2], [2, 0, 4, 3, 1]] {
        let root = tempdir().unwrap();
        populate(root.path(), order);
        assert_export(root.path(), &reversed, &SORTED);
        assert_export(root.path(), &repeated, &SORTED);
    }
}
