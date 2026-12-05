#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cucicode_agent::stop::StopHandle;
use cucicode_orchestration::scripts::{arg_env, run_json_script, run_script, OUTPUT_LIMIT};

struct Plugin {
    dir: PathBuf,
}

impl Plugin {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("cucicode-script-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join(name), text).unwrap();
    }

    fn path(&self) -> String {
        self.dir.to_string_lossy().into_owned()
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn host_env() -> HashMap<String, String> {
    std::env::vars().collect()
}

fn exists(path: &Path) -> bool {
    path.exists()
}

#[tokio::test]
async fn runs_a_node_script_with_arg_variables_and_the_plugin_root() {
    let plugin = Plugin::new();
    plugin.write("show.cjs", "console.log(process.env.ARG_TICKET + '|' + process.env.CLAUDE_PLUGIN_ROOT + '|' + process.cwd());");
    let mut env = host_env();
    env.extend(arg_env(&[("ticket".to_owned(), "NEX-1".to_owned())].into_iter().collect()));
    let cwd = std::env::temp_dir();
    let result = run_script(&plugin.path(), "show.cjs", &cwd.to_string_lossy(), &env, Duration::from_secs(20), None).await;
    assert_eq!(result.exit_code, Some(0));
    let parts: Vec<&str> = result.stdout.trim().split('|').collect();
    assert_eq!((parts[0], parts[1]), ("NEX-1", plugin.path().as_str()));
    assert_eq!(std::fs::canonicalize(parts[2]).unwrap(), std::fs::canonicalize(&cwd).unwrap());
}

#[tokio::test]
async fn reports_the_exit_code_and_both_output_streams() {
    let plugin = Plugin::new();
    plugin.write("fail.cjs", "console.log('out'); console.error('err'); process.exit(3);");
    let result = run_script(&plugin.path(), "fail.cjs", &plugin.path(), &host_env(), Duration::from_secs(20), None).await;
    assert_eq!(result.exit_code, Some(3));
    assert_eq!(result.output, "out\n\nerr");
    assert_eq!(result.stdout.trim(), "out");
}

#[tokio::test]
async fn keeps_the_whole_stdout_while_clipping_the_shown_output() {
    let plugin = Plugin::new();
    let wanted = OUTPUT_LIMIT * 2;
    plugin.write("big.cjs", &format!("process.stdout.write('x'.repeat({wanted}) + '\\n{{\"done\":true}}');"));
    let result = run_script(&plugin.path(), "big.cjs", &plugin.path(), &host_env(), Duration::from_secs(20), None).await;
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(result.stdout.len(), wanted + "\n{\"done\":true}".len());
    assert!(result.output.starts_with('…'));
    assert!(result.output.chars().count() <= OUTPUT_LIMIT + 2);
    assert!(result.output.ends_with("{\"done\":true}"));
}

#[tokio::test]
async fn answers_a_picker_script_with_its_json_or_the_reason_it_failed() {
    let plugin = Plugin::new();
    plugin.write("ok.cjs", "console.log(JSON.stringify({ options: [1, 2] }));");
    plugin.write("bad.cjs", "console.log('not json');");
    plugin.write("broken.cjs", "console.log(JSON.stringify({ error: 'no token' })); process.exit(2);");
    let ok = run_json_script(&plugin.path(), "ok.cjs", &plugin.path(), &host_env()).await;
    assert_eq!((ok.error, ok.data.unwrap()["options"].clone()), (None, serde_json::json!([1, 2])));
    let bad = run_json_script(&plugin.path(), "bad.cjs", &plugin.path(), &host_env()).await;
    assert!(bad.error.unwrap().contains("didn't answer with JSON"));
    let broken = run_json_script(&plugin.path(), "broken.cjs", &plugin.path(), &host_env()).await;
    assert_eq!(broken.error.as_deref(), Some("no token"));
}

#[tokio::test]
async fn falls_back_through_the_python_launchers_and_says_when_none_exists() {
    let plugin = Plugin::new();
    plugin.write("hello.py", "print('hi from python')");
    let result = run_script(&plugin.path(), "hello.py", &plugin.path(), &host_env(), Duration::from_secs(20), None).await;
    match result.exit_code {
        Some(0) => assert_eq!(result.output, "hi from python"),
        other => {
            assert_eq!(other, None, "{result:?}");
            assert!(result.output.contains("on the PATH; none was found"), "{result:?}");
        }
    }
}

#[tokio::test]
async fn refuses_a_script_type_it_does_not_run() {
    let plugin = Plugin::new();
    plugin.write("a.rb", "puts 1");
    let result = run_script(&plugin.path(), "a.rb", &plugin.path(), &host_env(), Duration::from_secs(5), None).await;
    assert_eq!(result.exit_code, None);
    assert!(result.output.contains("runs only .py"));
}

#[tokio::test]
async fn stops_a_script_that_runs_too_long() {
    let plugin = Plugin::new();
    plugin.write("slow.cjs", "setTimeout(() => {}, 30000);");
    let result = run_script(&plugin.path(), "slow.cjs", &plugin.path(), &host_env(), Duration::from_millis(500), None).await;
    assert_eq!(result.exit_code, None);
    assert!(result.output.contains("(stopped after"));
}

#[tokio::test]
async fn stopping_a_run_also_ends_the_processes_its_script_started() {
    let plugin = Plugin::new();
    let marker = plugin.dir.join("grandchild-finished");
    let started = plugin.dir.join("grandchild-started");
    let grandchild = format!(
        "require('fs').writeFileSync({}, 'x'); setTimeout(() => require('fs').writeFileSync({}, 'x'), 2000)",
        serde_json::to_string(&started.to_string_lossy()).unwrap(),
        serde_json::to_string(&marker.to_string_lossy()).unwrap()
    );
    plugin.write(
        "parent.cjs",
        &format!("require('child_process').spawn(process.execPath, ['-e', {}], {{ stdio: 'inherit' }}); setTimeout(() => {{}}, 5000);", serde_json::to_string(&grandchild).unwrap()),
    );
    let handle = StopHandle::new();
    let stopper = handle.clone();
    let started_marker = started.clone();
    tokio::spawn(async move {
        let mut waited = 0;
        while !started_marker.exists() && waited < 200 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            waited += 1;
        }
        stopper.stop();
    });
    let signal = handle.signal();
    let result = run_script(&plugin.path(), "parent.cjs", &plugin.path(), &host_env(), Duration::from_secs(30), Some(&signal)).await;
    assert!(started.exists(), "the grandchild never started");
    tokio::time::sleep(Duration::from_millis(3500)).await;
    assert!(result.output.contains("stopped with the run"), "{result:?}");
    assert!(!exists(&marker), "the grandchild outlived its parent");
}
