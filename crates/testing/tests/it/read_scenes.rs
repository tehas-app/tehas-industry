//! The stand-in for a factory's read commands plays the table of scenes, and the table
//! leaves nothing out.

use testing::{
    READ_COMMANDS, READ_STATES, read_commit, read_played, read_scene, read_scenes, read_stand_in,
    read_table, read_table_lacks,
};

/// Each command in each state, by the stand-in: it ends, answers and leaves as the table
/// says, which `cargo xtask scenes` holds the factory's own programs to.
#[test]
fn the_stand_in_plays_each_scene_as_the_table_has_it() {
    let table = read_table(&read_scenes()).unwrap();
    let (mut played, mut wrong) = (0, Vec::new());
    for command in READ_COMMANDS {
        for state in READ_STATES {
            let scene = read_scene(&table, command, state);
            let scene = scene.unwrap_or_else(|| panic!("no line: {command}, {state}"));
            if scene.is_later {
                continue;
            }
            played += 1;
            let (seen, unfit) = read_stand_in(command, state);
            if seen != scene.seen {
                wrong.push(format!(
                    "{command}, {state}: {:?}\n    not {seen:?}",
                    scene.seen
                ));
            }
            wrong.extend(
                unfit
                    .iter()
                    .map(|e| format!("{command}, {state}: its schema: {e}")),
            );
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(played, 8 * READ_STATES.len());
}

/// Another kit can answer otherwise than the table says: its programs play it first, by `cargo
/// xtask scenes`, and then the table names their commit.
#[test]
fn the_programs_of_the_kit_played_the_table() {
    let table = read_scenes();
    assert_eq!(read_played(&table), Some(&*read_commit()));
}

/// A line that is taken out, said twice or without a reason is seen, and so is a word or
/// an exit status that no line names.
#[test]
fn nothing_is_left_out_of_the_table_without_a_reason() {
    let text = read_scenes();
    let table = read_table(&text).unwrap();
    assert_eq!(read_table_lacks(&table), Vec::<String>::new());
    for n in 0..table.len() {
        let mut less = table.clone();
        let gone = less.remove(n);
        let said = read_table_lacks(&less).join("\n");
        assert!(said.contains(&gone.command), "{gone:?}: {said}");
    }
    let without = |sign: &str| {
        let mut less = table.clone();
        for scene in &mut less {
            for part in [
                &mut scene.seen.answer,
                &mut scene.seen.then,
                &mut scene.seen.exit,
            ] {
                *part = part.replace(sign, "-");
            }
        }
        read_table_lacks(&less).join("\n")
    };
    for (sign, said) in [
        ("word=ahead", "ahead: a word"),
        ("unlisted=list-short", "list-short: a word"),
        ("removed*1", "removed: a word of the schemas"),
        ("75", "75: an exit status"),
    ] {
        assert!(without(sign).contains(said), "{sign}: {}", without(sign));
    }
    // "no" stands at `silent` alone: a line that the programs play is not taken from them.
    let is_silent = |line: &str| line.split('\t').nth(1) == Some("silent");
    for line in text.lines().filter(|l| l.ends_with("\tyes")) {
        assert!(!is_silent(line), "{line}");
        let taken = format!("{}\tno: nobody has looked at this", &line[..line.len() - 4]);
        let less = read_table(&text.replace(line, &taken)).unwrap();
        let said = read_table_lacks(&less).join("\n");
        assert!(said.contains("the programs can play it"), "{line}: {said}");
    }
    for real in ["", "no", "no: ", "later: soon", "perhaps"] {
        let line = format!("start\tready\topens\t-\t-\t{real}");
        assert!(read_table(&line).is_err(), "{real:?}");
    }
}
