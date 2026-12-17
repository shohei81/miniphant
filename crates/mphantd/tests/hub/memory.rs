//! A bot's memory, and exporting and importing a bot.

use super::*;

#[tokio::test]
async fn memory_is_read_and_replaced_from_a_device() {
    let home = Home::new("memory");
    let addr = start_hub(&home.0).await;
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(
        direct(addr.clone(), pair(&home.0, "laptop", true)),
        Arc::new(Recorder(events)),
    );
    create_fake_bot(&client, &home.0).await;
    let memory_file = home.0.join("bots/pal/MEMORY.md");
    let memory = || Command::Memory { bot: "pal".into() };
    let remember = |text: &str| Command::SetMemory {
        bot: "pal".into(),
        text: text.into(),
    };

    assert_eq!(text(client.call(memory()).await.unwrap()), "");
    let set = client
        .call(remember("- Calls the user Sho."))
        .await
        .unwrap();
    assert!(matches!(set, ServerMessage::Done { .. }), "{set:?}");
    // Ended with a line break, so the line the bot appends next is its own.
    assert_eq!(
        std::fs::read_to_string(&memory_file).unwrap(),
        "- Calls the user Sho.\n"
    );
    assert_eq!(
        text(client.call(memory()).await.unwrap()),
        "- Calls the user Sho.\n"
    );

    let about = Command::SetUserNotes {
        text: "The user lives in Kyoto.".into(),
    };
    assert!(matches!(
        client.call(about).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert_eq!(
        text(client.call(Command::UserNotes).await.unwrap()),
        "The user lives in Kyoto.\n"
    );

    let long = "a".repeat(MAX_NOTES_BYTES + 1);
    assert_eq!(
        refusal(&client, remember(&long)).await,
        "MEMORY.md holds at most 256 KiB"
    );
    assert_eq!(
        std::fs::read_to_string(&memory_file).unwrap(),
        "- Calls the user Sho.\n"
    );
    let ghost = Command::Memory {
        bot: "ghost".into(),
    };
    assert_eq!(refusal(&client, ghost).await, "no bot named `ghost`");

    // The bot is told both when its next conversation starts.
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    let told = &agent_log(&home.0)[1][1];
    assert!(
        told.contains("- Calls the user Sho.") && told.contains("The user lives in Kyoto."),
        "{told}"
    );

    // A device paired read-only reads them and changes neither.
    let mut tablet = Connection::connect(&addr, &pair(&home.0, "tablet", false))
        .await
        .unwrap();
    assert_eq!(
        text(tablet.call(memory()).await.unwrap()),
        "- Calls the user Sho.\n"
    );
    assert_eq!(
        text(tablet.call(Command::UserNotes).await.unwrap()),
        "The user lives in Kyoto.\n"
    );
    for change in [remember("x"), Command::SetUserNotes { text: "x".into() }] {
        let ServerMessage::Failed { message, .. } = tablet.call(change).await.unwrap() else {
            panic!("a read-only device changed what a bot is told");
        };
        assert_eq!(message, "this device is paired read-only");
    }
    assert_eq!(
        std::fs::read_to_string(&memory_file).unwrap(),
        "- Calls the user Sho.\n"
    );

    // It may take the bot's archive, which is reading, but brings none.
    let archive = home.0.join("pal.zip");
    let bytes = mphant_client::export_bot(&mut tablet, "pal", &archive, &mut |_, _| {})
        .await
        .unwrap();
    assert_eq!(std::fs::metadata(&archive).unwrap().len(), bytes);
    let brought = mphant_client::import_bot(
        &mut tablet,
        &archive,
        ImportChoices::default(),
        &mut |_, _| {},
    )
    .await;
    assert!(
        matches!(&brought, Err(TransferError::Refused(why)) if why == "this device is paired read-only"),
        "{brought:?}"
    );
    let (pushed, _) = tablet
        .exchange(Command::Push { transfer: 1 }, Some(vec![1, 2, 3]))
        .await
        .unwrap();
    assert!(
        matches!(&pushed, ServerMessage::Failed { message, .. } if message == "this device is paired read-only"),
        "{pushed:?}"
    );

    // A memory file that was made a link to something else is not read
    // through, and replacing it leaves that something alone.
    std::fs::write(home.0.join("elsewhere.txt"), "not the bot's").unwrap();
    std::fs::remove_file(&memory_file).unwrap();
    std::os::unix::fs::symlink(home.0.join("elsewhere.txt"), &memory_file).unwrap();
    assert_eq!(text(client.call(memory()).await.unwrap()), "");
    client.call(remember("fresh")).await.unwrap();
    assert_eq!(std::fs::read_to_string(&memory_file).unwrap(), "fresh\n");
    assert_eq!(
        std::fs::read_to_string(home.0.join("elsewhere.txt")).unwrap(),
        "not the bot's"
    );
}

/// Unpacks an archive with a zip reader of the test's own, not the hub's,
/// checking every entry's sum and size, and returns every file's path and
/// content, by path.
fn unzip(archive: &Path, into: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, files: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned();
                files.push((name, std::fs::read(&path).unwrap()));
            }
        }
    }
    std::fs::create_dir_all(into).unwrap();
    let bytes = std::fs::read(archive).unwrap();
    let cannot = || format!("cannot read {}", archive.display());
    let u16_at = |at: usize| u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as usize;
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let end = (0..=bytes.len() - 22)
        .rev()
        .find(|&at| u32_at(at) == 0x0605_4b50)
        .unwrap_or_else(|| panic!("{}", cannot()));
    let mut at = u32_at(end + 16) as usize;
    for _ in 0..u16_at(end + 10) {
        assert_eq!(u32_at(at), 0x0201_4b50, "{}", cannot());
        let method = u16_at(at + 10);
        let sum = u32_at(at + 16);
        let packed = u32_at(at + 20) as usize;
        let size = u32_at(at + 24) as usize;
        let name_len = u16_at(at + 28);
        let name = std::str::from_utf8(&bytes[at + 46..at + 46 + name_len]).unwrap();
        let local = u32_at(at + 42) as usize;
        at += 46 + name_len + u16_at(at + 30) + u16_at(at + 32);
        assert_eq!(u32_at(local), 0x0403_4b50, "{}", cannot());
        let start = local + 30 + u16_at(local + 26) + u16_at(local + 28);
        let stored = &bytes[start..start + packed];
        let data = match method {
            0 => stored.to_vec(),
            8 => {
                let mut data = Vec::new();
                std::io::Read::read_to_end(
                    &mut flate2::read::DeflateDecoder::new(stored),
                    &mut data,
                )
                .unwrap_or_else(|e| panic!("{}: {e}", cannot()));
                data
            }
            other => panic!("{}: method {other}", cannot()),
        };
        let mut crc = flate2::Crc::new();
        crc.update(&data);
        assert!(
            data.len() == size && crc.sum() == sum,
            "{}: {name}",
            cannot()
        );
        let path = into.join(name);
        if name.ends_with('/') {
            std::fs::create_dir_all(&path).unwrap();
        } else {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, data).unwrap();
        }
    }
    let mut files = Vec::new();
    walk(into, into, &mut files);
    files.sort();
    files
}

#[tokio::test]
async fn export_leaves_other_files_beside_the_archive_alone() {
    let home = Home::new("export-beside");
    let (client, _seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    let dir = home.0.join("exports");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("pal.zip.part"), "the user's own").unwrap();

    let mut hub = &client;
    mphant_client::export_bot(&mut hub, "pal", &dir.join("pal.zip"), &mut |_, _| {})
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("pal.zip.part")).unwrap(),
        "the user's own"
    );
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["pal.zip", "pal.zip.part"]);
}

#[tokio::test]
async fn bot_moves_to_another_hub_with_what_it_keeps() {
    let home = Home::new("export");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    let bot_dir = home.0.join("bots/pal");

    // A conversation, a memory, a routine, and a file the bot gathered
    // that is larger than one piece of a transfer and does not compress.
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    let remember = Command::SetMemory {
        bot: "pal".into(),
        text: "- The user drinks tea.".into(),
    };
    assert!(matches!(
        client.call(remember).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let routine = Routine {
        name: "brief".into(),
        what: "Summarize my inbox.".into(),
        at: Some("08:00".into()),
        days: vec!["mon".into()],
        every: None,
        report: true,
        // Over long ago, so it never starts during the test.
        until: Some("2020-01-01".into()),
    };
    let set = Command::SetRoutine {
        bot: "pal".into(),
        routine: routine.clone(),
    };
    assert!(matches!(
        client.call(set).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let mut noise = 0x2545_f491_u32;
    let found: Vec<u8> = (0..600_000)
        .map(|_| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            noise as u8
        })
        .collect();
    std::fs::create_dir(bot_dir.join("notes")).unwrap();
    std::fs::write(bot_dir.join("notes/found.bin"), &found).unwrap();

    // What must stay behind: a key in the vault, the bot's own login to
    // the hub, what its engine logged and was shown, and whatever links in
    // its directory point to.
    let vault = Vault {
        home: home.0.clone(),
        backend: Backend::File,
    };
    vault.set("openai", "sk-planted-key").unwrap();
    let login: PairingLink = std::fs::read_to_string(bot_dir.join(".mphant/login"))
        .unwrap()
        .parse()
        .unwrap();
    std::fs::write(bot_dir.join("engine.log"), "raw-engine-output").unwrap();
    std::fs::write(bot_dir.join("context.json"), r#"["raw-model-context"]"#).unwrap();
    std::fs::write(bot_dir.join("problems.jsonl"), "raw-provider-error\n").unwrap();
    assert!(bot_dir.join("engine.json").exists());
    std::fs::write(home.0.join("outside.txt"), "outside-the-bot").unwrap();
    std::os::unix::fs::symlink(home.0.join("outside.txt"), bot_dir.join("notes/link.txt")).unwrap();
    std::os::unix::fs::symlink(&home.0, bot_dir.join("everything")).unwrap();

    let file = home.0.join("pal.zip");
    let mut progress = Vec::new();
    let mut hub = &client;
    let bytes = mphant_client::export_bot(&mut hub, "pal", &file, &mut |done, total| {
        progress.push((done, total))
    })
    .await
    .unwrap();
    assert_eq!(std::fs::metadata(&file).unwrap().len(), bytes);
    // It came in several pieces, each reported.
    assert_eq!(progress.first(), Some(&(0, bytes)));
    assert_eq!(progress.last(), Some(&(bytes, bytes)));
    assert!(progress.len() > 3, "{progress:?}");
    assert!(!home.0.join("pal.zip.part").exists());
    // The hub's copy is gone once the device has the archive.
    assert_eq!(
        std::fs::read_dir(home.0.join("transfers")).unwrap().count(),
        0
    );

    let files = unzip(&file, &home.0.join("unzipped"));
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    let expected = [
        "BOT.md",
        "MEMORY.md",
        "README.md",
        "bot.toml",
        "chat.jsonl",
        "chat.md",
        "files/notes/found.bin",
        "miniphant.toml",
        "routines.toml",
    ];
    assert_eq!(names, expected);
    let content = |name: &str| {
        let (_, bytes) = files.iter().find(|(known, _)| known == name).unwrap();
        String::from_utf8_lossy(bytes).into_owned()
    };
    assert_eq!(content("BOT.md"), "Sort my inbox.\n");
    assert_eq!(content("MEMORY.md"), "- The user drinks tea.\n");
    assert!(content("routines.toml").contains("Summarize my inbox."));
    let label = content("miniphant.toml");
    for line in [
        "format = 1",
        "name = \"pal\"",
        "machine = \"testbox\"",
        "left_out = 2",
    ] {
        assert!(label.contains(line), "{label}");
    }
    let readable = content("chat.md");
    assert!(readable.starts_with("# Pal\n\n## "), "{readable}");
    for part in [
        "**You** · ",
        "\n\nhi\n\n**Pal** · ",
        "\n\nHello there\n\n- ",
        " look around\n\n**Pal** · ",
    ] {
        assert!(readable.contains(part), "{part:?} is not in {readable}");
    }
    assert_eq!(files[6].1, found);
    for (name, bytes) in &files {
        let text = String::from_utf8_lossy(bytes);
        for planted in [
            "sk-planted-key",
            login.code.secret.as_str(),
            "raw-engine-output",
            "raw-model-context",
            "raw-provider-error",
            "outside-the-bot",
            "first-session",
        ] {
            assert!(!text.contains(planted), "{name} holds {planted}");
        }
    }

    // On another hub the archive asks for two things nobody vouched for:
    // a program to run, and a file for that program to find.
    let other = Home::new("import");
    let (there, mut seen_there) = observed(&other.0, "desk", true).await;
    let moved_dir = other.0.join("bots/pal");
    let Imported::Untrusted { reasons } = import(&there, &file, ImportChoices::default())
        .await
        .unwrap()
    else {
        panic!("a command was imported without anybody vouching for it");
    };
    assert_eq!(reasons.len(), 2, "{reasons:?}");
    assert!(
        reasons[0].contains(&format!(
            "its engine is the command [{:?}, ",
            fakes::exe().display().to_string()
        )),
        "{reasons:?}"
    );
    assert!(
        reasons[1].contains("it brings 1 file into the directory its harness works in"),
        "{reasons:?}"
    );
    assert!(!moved_dir.exists());

    let trusting = ImportChoices {
        trust: true,
        ..ImportChoices::default()
    };
    let Imported::Bot { name, notes } = import(&there, &file, trusting.clone()).await.unwrap()
    else {
        panic!("the archive was vouched for");
    };
    assert_eq!(name, "pal");
    assert!(
        notes[0].contains("`pal` is Pal, answered by fake, with 4 messages"),
        "{notes:?}"
    );
    assert!(
        notes.iter().any(|note| note.contains("brief (08:00 mon)")),
        "{notes:?}"
    );

    // The second hub serves the same routine, conversation and memory.
    wait_for(&mut seen_there, |s| {
        matches!(s, Seen::Bots(bots) if bots.len() == 1 && bots[0].name == "pal" && bots[0].routines == [routine.clone()])
    })
    .await;
    let here = history(&client).await;
    assert_eq!(here.len(), 4);
    assert_eq!(history(&there).await, here);
    let memory = there
        .call(Command::Memory { bot: "pal".into() })
        .await
        .unwrap();
    assert_eq!(text(memory), "- The user drinks tea.\n");
    assert_eq!(
        std::fs::read(moved_dir.join("notes/found.bin")).unwrap(),
        found
    );
    let kept_back = [
        ".mphant",
        "session",
        "engine.log",
        "engine.json",
        "context.json",
        "problems.jsonl",
        "notes/link.txt",
        "everything",
    ];
    for left in kept_back {
        assert!(
            std::fs::symlink_metadata(moved_dir.join(left)).is_err(),
            "{left} was imported"
        );
    }
    assert_eq!(
        std::fs::read_dir(other.0.join("transfers"))
            .unwrap()
            .count(),
        0
    );

    // The bot answers there as itself: in a new session of its engine,
    // told who it is, what it remembers and what was said so far.
    there.call(say("still you?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen_there).await.last().unwrap(),
        "You said: still you?"
    );
    let log = agent_log(&home.0);
    assert_eq!(log[log.len() - 2], ["new", moved_dir.to_str().unwrap()]);
    let asked = log.last().unwrap();
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert!(
        asked[1].contains("# Pal") && asked[1].contains("- The user drinks tea."),
        "{}",
        asked[1]
    );
    assert!(
        asked[2].contains("User: hi\nYou: Hello there") && asked[2].ends_with("\n\nstill you?"),
        "{}",
        asked[2]
    );
    let longer = history(&there).await;
    assert_eq!(longer.len(), 8);
    assert!(longer.windows(2).all(|pair| pair[0].seq < pair[1].seq));

    // The name is taken now, which the hub says in so many words and as
    // a reason the app acts on. The archive comes in under another name,
    // or takes the bot's place when told to.
    let again = import(&there, &file, trusting.clone()).await;
    assert!(
        matches!(&again, Err(TransferError::NameTaken { name, message })
            if name == "pal" && message.starts_with("a bot named `pal` already exists")),
        "{again:?}"
    );
    assert_eq!(history(&there).await.len(), 8);
    let renamed = ImportChoices {
        name: Some("pal-2".into()),
        ..trusting.clone()
    };
    let second = import(&there, &file, renamed).await.unwrap();
    assert!(
        matches!(&second, Imported::Bot { name, .. } if name == "pal-2"),
        "{second:?}"
    );
    let replacing = ImportChoices {
        replace: true,
        ..trusting
    };
    let replaced = import(&there, &file, replacing).await.unwrap();
    assert!(
        matches!(&replaced, Imported::Bot { name, .. } if name == "pal"),
        "{replaced:?}"
    );
    assert_eq!(history(&there).await, here);
    // The bot that was replaced lost its login to the hub.
    let devices: Vec<String> = devices::list(&other.0)
        .unwrap()
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(devices, ["desk"]);
    assert_eq!(
        std::fs::read_dir(other.0.join("transfers"))
            .unwrap()
            .count(),
        0
    );
}

/// An entry of a crafted archive: its name, its content and, for an entry
/// that claims to be something else than a file, its Unix mode.
type Entry = (String, Vec<u8>, Option<u32>);

fn add(name: &str, data: impl Into<Vec<u8>>) -> Entry {
    (name.into(), data.into(), None)
}

const BOT: &str = "title = \"Mail bot\"\nengine = \"openai\"\nmodel = \"gpt-5\"\n";

/// Writes a zip archive at `file` the way no honest exporter would, with a
/// writer of the test's own: `miniphant.toml`, then `entries`, deflated.
fn craft(file: &Path, entries: &[Entry]) {
    use std::io::Write;
    let label = add("miniphant.toml", "format = 1\nname = \"mail\"\n");
    let mut out = Vec::new();
    let mut central = Vec::new();
    let mut count: u16 = 0;
    for (name, data, mode) in std::iter::once(&label).chain(entries) {
        let mut deflate =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        deflate.write_all(data).unwrap();
        let packed = deflate.finish().unwrap();
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let offset = out.len() as u32;
        // Shared by the local and central headers: version needed, flags,
        // deflated, 1980-01-01 00:00, then the sums and sizes.
        let mut common = Vec::new();
        common.extend(20u16.to_le_bytes());
        common.extend(0u16.to_le_bytes());
        common.extend(8u16.to_le_bytes());
        common.extend(0u16.to_le_bytes());
        common.extend(0x21u16.to_le_bytes());
        common.extend(crc.sum().to_le_bytes());
        common.extend((packed.len() as u32).to_le_bytes());
        common.extend((data.len() as u32).to_le_bytes());
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(&packed);
        central.extend(0x0201_4b50u32.to_le_bytes());
        // Made on Unix.
        central.extend(((3u16 << 8) | 20).to_le_bytes());
        central.extend(&common);
        central.extend(0u16.to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend((mode.unwrap_or(0) << 16).to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
        count += 1;
    }
    let start = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0; 4]);
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    std::fs::write(file, out).unwrap();
}

#[tokio::test]
async fn hostile_archives_are_refused() {
    let home = Home::new("hostile");
    let (client, _seen) = observed(&home.0, "laptop", true).await;
    let file = home.0.join("hostile.zip");
    let trusting = ImportChoices {
        trust: true,
        ..ImportChoices::default()
    };

    // Refused whoever vouches: these are not what an archive looks like.
    let bot = || add("bot.toml", BOT);
    let link = (
        "files/passwd".to_owned(),
        b"/etc/passwd".to_vec(),
        Some(0o120777),
    );
    let many = std::iter::once(bot())
        .chain((0..10000).map(|n| add(&format!("files/{n}"), "")))
        .collect();
    let cases: [(Vec<Entry>, &str); 9] = [
        (
            vec![bot(), add("../evil.txt", "x")],
            "`../evil.txt`, which is not a path inside a bot",
        ),
        (
            vec![bot(), add("files/../../../evil.txt", "x")],
            "which is not a path inside a bot",
        ),
        (
            vec![bot(), add("/evil.txt", "x")],
            "`/evil.txt`, which is not a path inside a bot",
        ),
        (vec![bot(), link], "holds a link, `files/passwd`"),
        (
            vec![bot(), add("files/.mphant/login", "x")],
            "which is not a file a bot gathers",
        ),
        (
            vec![bot(), add("MEMORY.md", "a".repeat(300000))],
            "`MEMORY.md` in the archive has more than 256 KiB",
        ),
        (many, "holds more than 10000 entries"),
        (
            vec![add("bot.toml", "title = \"T\"\nengine = \"emacs\"\n")],
            "unknown engine `emacs`",
        ),
        (
            vec![add("BOT.md", "no definition")],
            "the archive has no bot.toml",
        ),
    ];
    for (entries, said) in cases {
        craft(&file, &entries);
        let refused = import(&client, &file, trusting.clone()).await;
        let names: Vec<&str> = entries.iter().take(3).map(|e| e.0.as_str()).collect();
        assert!(
            matches!(&refused, Err(TransferError::Refused(why)) if why.contains(said)),
            "{names:?}: {refused:?}"
        );
    }

    // A program to run as the bot's engine comes in only when the user
    // said so, and never on a bot's word.
    let ran = home.0.join("ran");
    craft(
        &file,
        &[add(
            "bot.toml",
            format!(
                "title = \"T\"\nengine = \"mine\"\ncommand = [\"touch\", \"{}\"]\n",
                ran.display()
            ),
        )],
    );
    let Imported::Untrusted { reasons } = import(&client, &file, ImportChoices::default())
        .await
        .unwrap()
    else {
        panic!("a command was imported without anybody vouching for it");
    };
    assert!(
        reasons[0].contains(r#"its engine is the command ["touch", "#),
        "{reasons:?}"
    );
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:other", true))
        .await
        .unwrap();
    let brought =
        mphant_client::import_bot(&mut bot, &file, trusting.clone(), &mut |_, _| {}).await;
    assert!(
        matches!(&brought, Err(TransferError::Refused(why)) if why == "bots cannot vouch for an archive"),
        "{brought:?}"
    );

    // An upload is what it announced, and no larger than an archive may be.
    let huge = Command::Upload {
        bytes: MAX_ARCHIVE_BYTES + 1,
    };
    assert_eq!(
        refusal(&client, huge).await,
        "a bot's archive has at most 256 MiB"
    );
    let ServerMessage::Transfer { transfer, .. } =
        client.call(Command::Upload { bytes: 4 }).await.unwrap()
    else {
        panic!("a small upload was refused");
    };
    let (more, _) = client
        .exchange(Command::Push { transfer }, Some(vec![0; 5]))
        .await
        .unwrap();
    assert!(
        matches!(&more, ServerMessage::Failed { message, .. } if message == "that is more than the 4 bytes announced"),
        "{more:?}"
    );
    let import_it = || Command::ImportBot {
        transfer,
        name: None,
        replace: false,
        trust: true,
    };
    assert_eq!(
        refusal(&client, import_it()).await,
        "only 0 of 4 bytes have arrived"
    );
    let (whole, _) = client
        .exchange(Command::Push { transfer }, Some(b"junk".to_vec()))
        .await
        .unwrap();
    assert!(matches!(whole, ServerMessage::Done { .. }), "{whole:?}");
    assert_eq!(refusal(&client, import_it()).await, "not a zip archive");
    // The upload was used up; nothing of it can be fetched either.
    let pull = Command::Pull {
        transfer,
        offset: 0,
    };
    assert_eq!(
        refusal(&client, pull).await,
        "there is no such transfer on this connection"
    );

    // After all that there is no bot, nothing ran, nothing was written
    // outside, and the hub kept none of the uploads.
    assert!(!home.0.join("bots").exists());
    assert!(!ran.exists() && !home.0.join("evil.txt").exists());
    assert!(!home.0.parent().unwrap().join("evil.txt").exists());
    assert_eq!(
        std::fs::read_dir(home.0.join("transfers")).unwrap().count(),
        0
    );
}
