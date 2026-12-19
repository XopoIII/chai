use super::*;
use std::cell::Cell;

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "chai-inspect-{name}-{}-{nanos}",
        std::process::id()
    ));
    assert!(std::fs::create_dir_all(&dir).is_ok());
    dir
}

fn age(path: &Path, seconds: u64) {
    let file = std::fs::File::options()
        .write(true)
        .open(path)
        .expect("open for mtime");
    file.set_modified(SystemTime::now() - Duration::from_secs(seconds))
        .expect("set mtime");
}

fn settled_file(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
    let path = dir.join(name);
    assert!(std::fs::write(&path, content).is_ok());
    age(&path, 30);
    path
}

#[test]
fn a_settled_file_is_inspected_once_and_reused() {
    let dir = temp_dir("reuse");
    let cache = dir.join("cache.tsv");
    let binary = settled_file(&dir, "agy", b"stock bytes");
    let calls = Cell::new(0);
    let run = || {
        cached_at(&cache, "agy", &binary, || {
            calls.set(calls.get() + 1);
            Ok("stock".to_owned())
        })
    };
    assert_eq!(run().as_deref(), Ok("stock"));
    assert_eq!(run().as_deref(), Ok("stock"));
    assert_eq!(calls.get(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_fresh_file_is_not_remembered_while_it_may_still_be_writing() {
    let dir = temp_dir("fresh");
    let cache = dir.join("cache.tsv");
    let binary = dir.join("agy");
    assert!(std::fs::write(&binary, b"just written").is_ok());
    let calls = Cell::new(0);
    let run = || {
        cached_at(&cache, "agy", &binary, || {
            calls.set(calls.get() + 1);
            Ok("patched".to_owned())
        })
    };
    assert!(run().is_ok());
    assert!(run().is_ok());
    assert_eq!(calls.get(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_changed_file_is_inspected_again() {
    let dir = temp_dir("change");
    let cache = dir.join("cache.tsv");
    let binary = settled_file(&dir, "agy", b"first");
    let calls = Cell::new(0);
    let first = cached_at(&cache, "agy", &binary, || {
        calls.set(calls.get() + 1);
        Ok("stock".to_owned())
    });
    assert_eq!(first.as_deref(), Ok("stock"));

    assert!(std::fs::write(&binary, b"second version").is_ok());
    age(&binary, 30);
    let second = cached_at(&cache, "agy", &binary, || {
        calls.set(calls.get() + 1);
        Ok("patched".to_owned())
    });
    assert_eq!(second.as_deref(), Ok("patched"));
    assert_eq!(calls.get(), 2);

    assert!(std::fs::write(&binary, b"third version").is_ok());
    age(&binary, 20);
    let third = cached_at(&cache, "agy", &binary, || {
        calls.set(calls.get() + 1);
        Ok("partial".to_owned())
    });
    assert_eq!(third.as_deref(), Ok("partial"));
    assert_eq!(calls.get(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn errors_are_not_remembered() {
    let dir = temp_dir("errors");
    let cache = dir.join("cache.tsv");
    let binary = settled_file(&dir, "agy", b"bytes");
    let calls = Cell::new(0);
    let run = || {
        cached_at(&cache, "agy", &binary, || {
            calls.set(calls.get() + 1);
            Err("unreadable".to_owned())
        })
    };
    assert!(run().is_err());
    assert!(run().is_err());
    assert_eq!(calls.get(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cache_lines_round_trip_and_malformed_lines_are_skipped() {
    let entries = parse_entries(
        "# chai inspect cache v1\n\
         agy\t/tmp/agy\tpatched\t12\t34\t56\n\
         bad line\n\
         agy\t/tmp/other\tbad\t1\t2\n\
         lsp\t/tmp/server\tstock\t99\t100\t7\n",
    );
    assert_eq!(entries.len(), 2);
    let entry = entries
        .get(&("agy".to_owned(), "/tmp/agy".to_owned()))
        .expect("agy entry");
    assert_eq!(entry.verdict, "patched");
    assert_eq!(
        entry.stamp,
        Stamp {
            size: 12,
            secs: 34,
            nanos: 56
        }
    );
    assert!(!cacheable("line\nbreak"));
    assert!(!cacheable(""));
    assert!(!cacheable("tab\tinside"));
}

#[test]
fn the_cache_stays_bounded() {
    let mut entries = Entries::new();
    for index in 0..(MAX_ENTRIES + 10) {
        let key = ("agy".to_owned(), format!("/missing/{index}"));
        entries.insert(
            key,
            Entry {
                stamp: Stamp {
                    size: 1,
                    secs: 1,
                    nanos: 0,
                },
                verdict: "stock".to_owned(),
            },
        );
    }
    prune(&mut entries);
    assert!(entries.len() <= MAX_ENTRIES);
}
