//! `blocks.get_box`: many cells at once, within the questions of an event and the bounds of an answer.

use super::*;

/// The lines a handler of a broken block writes.
fn says(source: &str) -> Vec<String> {
    let mut host = loaded(&format!("blocks.on_broken(function(event) {source} end)"));
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    tick.lines.into_iter().map(|(_, line)| line).collect()
}

/// The world of the tests has one block all along y = 0, and nothing loaded elsewhere.
#[test]
fn a_box_is_a_list_with_false_where_nothing_is_loaded() {
    let lines = says(
        "local box = blocks.get_box({ x = 1, y = 1, z = -4 }, { x = 0, y = 0, z = -5 })
        print(#box)
        print(table.unpack(box))
        local one = blocks.get_box(event.at, event.at)
        print(#one, one[1])",
    );
    let block = "ns:block";
    let below = [block; 4].join("\t");
    assert_eq!(
        lines,
        [
            "8".to_owned(),
            format!("{below}\tfalse\tfalse\tfalse\tfalse"),
            format!("1\t{block}"),
        ]
    );
}

/// What a script could only read cell by cell, 256 of them at most.
#[test]
fn a_cube_of_seven_leaves_room_for_more_questions() {
    let lines = says(
        "local at = event.at
        local box = blocks.get_box({ x = at.x - 3, y = at.y - 3, z = at.z - 3 },
                                   { x = at.x + 3, y = at.y + 3, z = at.z + 3 })
        local solid = 0
        for _, block in box do if block then solid += 1 end end
        local asked = 0
        while pcall(blocks.get, at) do asked += 1 end
        print(#box, solid, asked)",
    );
    assert_eq!(lines, ["343\t49\t245"]);
}

/// The guest counts a box as the host does: the one too many is an error of the script, never the end of it. It comes
/// before the steps run out, which would be.
#[test]
fn the_largest_box_is_half_of_an_events_questions() {
    let mut host = loaded(
        "local events = 0
        blocks.on_broken(function()
            events += 1
            local read = 0
            while pcall(blocks.get_box, { x = 0, y = 0, z = 0 }, { x = 15, y = 15, z = 15 }) do read += 1 end
            print(events, read)
        end)",
    );
    for expected in ["1\t2", "2\t2"] {
        host.push(broken(7));
        let tick = run(&mut host);
        assert_eq!(tick.failures, []);
        assert_eq!(printed(&tick), [expected]);
        // Each question is steps of the tick, however fast the answer comes.
        assert!(tick.steps > 256 * 1000, "{}", tick.steps);
    }
}

#[test]
fn a_box_past_its_bounds_is_an_error_a_script_goes_on_from() {
    for corners in [
        "{ x = 0, y = 0, z = 0 }, { x = 4096, y = 0, z = 0 }",
        "{ x = 0, y = 0, z = 0 }, { x = 15, y = 15, z = 16 }",
        "{ x = 0, y = 0, z = 0 }, { x = 65535, y = 0, z = 65535 }",
        "{ x = -2147483648, y = -2147483648, z = -2147483648 }, { x = 2147483647, y = 2147483647, z = 2147483647 }",
        "{ x = 0.5, y = 0, z = 0 }, { x = 1, y = 0, z = 0 }",
        "{ x = 0, y = 0, z = 0 }",
        "nil, nil",
    ] {
        let lines = says(&format!(
            "print(pcall(function() return blocks.get_box({corners}) end), blocks.get(event.at))"
        ));
        let [line] = &lines[..] else {
            panic!("{lines:?}");
        };
        assert!(
            line.starts_with("false") && line.ends_with("ns:block"),
            "{line}"
        );
    }
    let lines = says("print(#blocks.get_box({ x = 0, y = 0, z = 0 }, { x = 4095, y = 0, z = 0 }))");
    assert_eq!(lines, ["4096"]);
}

/// The host writes names in the memory of the guest: no more of them than one answer may hold.
#[test]
fn names_too_long_together_are_an_error() {
    let mut host = host(Limits {
        answer_bytes: 1024,
        ..Limits::default()
    });
    let at = format!("{{ x = 0, y = {LONG_NAMES}, z = 0 }}");
    let source =
        format!("blocks.on_broken(function() print(pcall(blocks.get_box, {at}, {at})) end)");
    host.load("ns:test", &source).expect("loads");
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let said = printed(&tick);
    assert!(said[0].contains("script_answer_kib"), "{said:?}");
}

#[test]
fn a_box_is_read_while_an_action_is_decided_and_never_as_a_script_loads() {
    let mut host = loaded(
        "blocks.on_breaking(function(event)
            local box = blocks.get_box(event.at, { x = event.at.x + 1, y = event.at.y, z = event.at.z })
            blocks.refuse(box[2])
        end)",
    );
    let (_, refused) = host.decide(Flat, &breaking(7));
    assert_eq!(refused.expect("refused").why, "ns:block");
    let why = refused_at_load("blocks.get_box({ x = 0, y = 0, z = 0 }, { x = 0, y = 0, z = 0 })");
    assert!(why.contains("from a handler"), "{why}");
}
