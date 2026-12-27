//! What a pack keeps: its values, the bounds that hold it, and what a failure takes back.

use super::*;

/// The changes of one broken block on a host running `source` as `ns:test`.
fn changes(host: &mut ScriptHost<Flat>) -> Vec<Change> {
    host.push(broken(7));
    let tick = run(host);
    assert_eq!(tick.failures, []);
    tick.changes
}

fn on_broken(source: &str) -> String {
    format!("blocks.on_broken(function(event) {source} end)")
}

/// The lines `source` prints when a block is broken, on a host with `limits`.
fn printed(limits: Limits, source: &str) -> Vec<String> {
    let mut host = host(limits);
    host.load("ns:test", &on_broken(source)).expect("loads");
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    tick.lines.into_iter().map(|(_, line)| line).collect()
}

/// The one change of `changes`, restored into a new host and checked by `source` there.
fn read_back(changes: &[Change], source: &str) {
    let mut host = host(Limits::default());
    for change in changes {
        let value = change.value.clone().expect("a value");
        host.restore(&change.pack, &change.key, value);
    }
    host.load("ns:other", &on_broken(source)).expect("loads");
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
}

#[test]
fn every_kind_of_value_comes_back_as_it_was() {
    let mut host = loaded(&on_broken(
        r#"
        assert(storage.get("all") == nil)
        local all = {
            yes = true, no = false, half = -0.5, big = 2^52, text = "é\0x", empty = "",
            list = { 1, 2, { 3 } }, nothing = {}, [7] = "seven", [1.5] = math.huge,
        }
        assert(storage.set("all", all))
        -- What is read is a copy, whole.
        local got = storage.get("all")
        got.list[1] = 99
        assert(storage.get("all").list[1] == 1)
        assert(storage.set("one é\0", 1))
        "#,
    ));
    let kept = changes(&mut host);
    let keys: Vec<(&str, &str)> = (kept.iter())
        .map(|change| (change.pack.as_str(), change.key.as_str()))
        .collect();
    assert_eq!(keys, [("ns", "all"), ("ns", "one é\0")]);
    read_back(
        &kept,
        r#"
        local all = storage.get("all")
        assert(all.yes == true and all.no == false and all.half == -0.5 and all.big == 2^52)
        assert(all.text == "é\0x" and all.empty == "" and next(all.nothing) == nil)
        assert(all.list[1] == 1 and all.list[2] == 2 and all.list[3][1] == 3)
        assert(all[7] == "seven" and all[1.5] == math.huge)
        assert(storage.get("one é\0") == 1)
        "#,
    );
}

#[test]
fn a_value_is_forgotten_and_only_a_change_is_saved() {
    let mut host = loaded(&on_broken(
        r#"
        local seen = storage.get("seen")
        if seen == nil then
            storage.set("seen", 1)
        elseif seen == 1 then
            -- What is already so is no change.
            storage.set("seen", 1)
            storage.set("never", nil)
            storage.set("seen", 2)
            storage.set("seen", 3)
        else
            storage.set("seen", nil)
        end
        "#,
    ));
    assert_eq!(changes(&mut host).len(), 1);
    let second = changes(&mut host);
    assert_eq!(second.len(), 1, "once a key: {second:?}");
    assert!(second[0].value.is_some());
    let third = changes(&mut host);
    assert_eq!(third[0].value, None);
}

#[test]
fn each_pack_keeps_its_own() {
    let mut host = host(Limits::default());
    host.load("one:a", &on_broken("storage.set('k', 'of one')"))
        .expect("loads");
    host.load("one:b", &on_broken("print(storage.get('k'))"))
        .expect("loads");
    host.load("two:a", &on_broken("print(storage.get('k'))"))
        .expect("loads");
    host.push(broken(7));
    let tick = run(&mut host);
    let lines: Vec<(&str, &str)> = (tick.lines.iter())
        .map(|(script, line)| (script.as_str(), line.as_str()))
        .collect();
    assert_eq!(lines, [("one:b", "of one"), ("two:a", "nil")]);
}

#[test]
fn a_failed_event_takes_back_what_it_set_and_gave() {
    for failure in ["error('no')", "while true do end"] {
        let mut host = host(Limits::default());
        host.restore("ns", "kept", vec![1, 2]);
        host.load(
            "ns:test",
            &on_broken(&format!(
                "storage.set('kept', nil) storage.set('new', 1) {failure}"
            )),
        )
        .expect("loads");
        host.load(
            "ns:after",
            &on_broken("assert(storage.get('kept') == true and storage.get('new') == nil)"),
        )
        .expect("loads");
        host.push(broken(7));
        let tick = run(&mut host);
        assert_eq!(tick.failures.len(), 1, "{:?}", tick.failures);
        assert_eq!(tick.failures[0].script, "ns:test");
        assert_eq!(tick.changes, []);
    }
}

#[test]
fn a_full_pack_keeps_no_more() {
    let limits = Limits {
        storage_bytes: 100,
        storage_keys: 2,
        ..Limits::default()
    };
    let lines = printed(
        limits,
        r#"
        print(storage.set("a", string.rep("x", 200)))
        print(storage.set("a", 1), storage.set("b", 2), storage.set("c", 3))
        print(storage.get("c"))
        -- One that is there may still change, and one forgotten leaves room.
        print(storage.set("a", 2), storage.set("b", nil), storage.set("c", 3))
        "#,
    );
    assert_eq!(
        lines,
        ["false", "true\ttrue\tfalse", "nil", "true\ttrue\ttrue"]
    );
}

#[test]
fn a_pack_past_a_lowered_bound_may_only_shrink() {
    let mut host = host(Limits {
        storage_bytes: 4,
        ..Limits::default()
    });
    // A string of 10 bytes, as the guest writes it.
    let mut value = vec![1, 4, 10, 0, 0, 0];
    value.extend([b'x'; 10]);
    host.restore("ns", "a", value);
    host.load(
        "ns:test",
        &on_broken(
            r#"
            assert(storage.get("a") == string.rep("x", 10))
            assert(not storage.set("a", string.rep("x", 11)))
            assert(not storage.set("b", 1))
            assert(storage.set("a", "x"))
            "#,
        ),
    )
    .expect("loads");
    assert_eq!(changes(&mut host).len(), 1);
}

#[test]
fn a_tick_sets_only_so_much() {
    let limits = Limits {
        storage_tick_bytes: 40,
        ..Limits::default()
    };
    let mut host = host(limits);
    host.load(
        "ns:test",
        "local n = 0 blocks.on_broken(function() \
             n += 1 print(storage.set('k' .. n, string.rep('x', 20))) end)",
    )
    .expect("loads");
    host.push(broken(7));
    host.push(broken(7));
    let tick = run(&mut host);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["true", "false"]);
    // The next tick has its own share.
    host.push(broken(7));
    assert_eq!(run(&mut host).lines[0].1, "true");
}

#[test]
fn what_cannot_be_kept_is_an_error() {
    for (source, why) in [
        ("storage.set('a', print)", "not a function"),
        ("storage.set('a', { [true] = 1 })", "not a boolean"),
        (
            "local t = {} t.t = t storage.set('a', t)",
            "inside one another",
        ),
        (
            "storage.set('a', string.rep('x', 20000))",
            "more than 16384",
        ),
        (
            // Each table holds the one below twice: written out, it doubles each time. The text in them
            // reaches the longest value before the steps of an event run out.
            "local t = string.rep('x', 100) for i = 1, 12 do t = { t, t } end storage.set('a', t)",
            "more than 16384",
        ),
        ("storage.set('', 1)", "a key is 1 to 256"),
        ("storage.set(string.rep('k', 257), 1)", "a key is 1 to 256"),
        ("storage.set('\\255', 1)", "a key is 1 to 256"),
        ("storage.get(1)", "a key is a string"),
        ("storage.set('a')", "or nil to forget"),
    ] {
        let found = failure_of(source);
        assert!(found.contains(why), "{source}: {found}");
    }
    let why = refused_at_load("storage.get('a')");
    assert!(why.contains("from a handler"), "{why}");
}

#[test]
fn keeping_is_counted_as_asking() {
    let why = failure_of("for i = 1, 1000 do storage.get('a') end");
    assert!(why.contains("questions"), "{why}");
}

#[test]
fn damaged_values_are_said_to_be() {
    let damaged: [&[u8]; 9] = [
        &[],
        &[2, 1],
        &[1],
        &[1, 9],
        &[1, 3, 0, 0],
        &[1, 4, 255, 255, 255, 255, b'x'],
        &[1, 5, 255, 255, 255, 255],
        // A table filed under a table, then one under "not a number".
        &[1, 5, 1, 0, 0, 0, 5, 0, 0, 0, 0, 1],
        &[1, 5, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0xf8, 0x7f, 1],
    ];
    // A thousand tables inside one another, each under the number 0.
    let mut deep = vec![1];
    for _ in 0..1000 {
        deep.extend([5, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    for value in damaged.into_iter().chain([deep.as_slice(), &[1, 2, 2]]) {
        let mut host = host(Limits::default());
        host.restore("ns", "a", value.to_vec());
        host.load("ns:test", &on_broken("storage.get('a')"))
            .expect("loads");
        host.push(broken(7));
        let tick = run(&mut host);
        assert_eq!(tick.failures.len(), 1, "{value:?}");
        let why = &tick.failures[0].why;
        assert!(why.contains("damaged"), "{value:?}: {why}");
    }
}
