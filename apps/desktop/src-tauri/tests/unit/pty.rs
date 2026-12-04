    use super::*;

    #[test]
    fn keeps_a_split_multibyte_character_for_the_next_chunk() {
        let mut chunker = Utf8Chunker::default();
        let bytes = "é✓".as_bytes();
        assert_eq!(chunker.push(&bytes[..1]), "");
        assert_eq!(chunker.push(&bytes[1..3]), "é");
        assert_eq!(chunker.push(&bytes[3..]), "✓");
        assert_eq!(chunker.push(b"plain"), "plain");
    }

    #[test]
    fn runs_a_command_in_a_real_pseudo_terminal_and_reads_its_output() {
        let pair = native_pty_system().openpty(size(80, 24)).expect("open a pseudo-terminal");
        let mut command = default_shell();
        if cfg!(windows) {
            command.args(["-NoProfile", "-Command", "Write-Output ('pty' + '-ok')"]);
        } else {
            command.args(["-c", "echo pty-ok"]);
        }
        let mut child = pair.slave.spawn_command(command).expect("start the shell");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().expect("reader");
        let mut writer = pair.master.take_writer().expect("writer");
        let (sender, receiver) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            let mut chunker = Utf8Chunker::default();
            let mut buffer = [0u8; 4096];
            while let Ok(read) = reader.read(&mut buffer) {
                if read == 0 || sender.send(chunker.push(&buffer[..read])).is_err() {
                    break;
                }
            }
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let mut output = String::new();
        while !output.contains("pty-ok") {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let Ok(chunk) = receiver.recv_timeout(remaining) else { break };
            // A terminal must answer a cursor position query; xterm.js does this in the app.
            if chunk.contains("\x1b[6n") {
                writer.write_all(b"\x1b[1;1R").expect("answer the cursor query");
            }
            output.push_str(&chunk);
        }
        let _ = child.kill();
        assert!(output.contains("pty-ok"), "unexpected terminal output: {output:?}");
    }

    #[test]
    fn replaces_invalid_bytes_instead_of_stalling() {
        let mut chunker = Utf8Chunker::default();
        assert_eq!(chunker.push(&[b'a', 0xff, b'b']), "a\u{fffd}b");
        assert_eq!(chunker.push(b"c"), "c");
    }
