//! sh: the shell. It prints a prompt, reads a line, splits it into words,
//! finds each program on PATH and starts it, with its input and output
//! joined to the next program by a pipe or sent to a file, waits for the
//! programs to end, and prints the prompt again. Built in: cd, pwd, exit,
//! export, jobs and fg.
use ghar::sys::*;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdout, Command, Stdio};

/// A piece of a command line: a word, or one of | < > >> &.
#[derive(PartialEq)]
enum Token {
    Word(String),
    Pipe,
    From,
    To,
    Append,
    Background,
}

/// The value of $NAME: an environment variable, or $? for the last status.
fn variable(name: &str, last_status: i32) -> String {
    if name == "?" { last_status.to_string() } else { std::env::var(name).unwrap_or_default() }
}

/// The characters of a line, read one by one, with a look at the next.
type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// The token for | < > >> or &, whose first character `c` has been read.
fn operator(c: char, chars: &mut Chars) -> Option<Token> {
    match c {
        '|' => Some(Token::Pipe),
        '<' => Some(Token::From),
        '>' if chars.peek() == Some(&'>') => {
            chars.next();
            Some(Token::Append)
        }
        '>' => Some(Token::To),
        '&' => Some(Token::Background),
        _ => None,
    }
}

/// Read up to the closing quote; the opening one, `quote`, has been read.
/// In '...' everything is kept as it is; in "..." a backslash keeps the next
/// character, and $NAME and $? are replaced.
fn read_quoted(quote: char, chars: &mut Chars, last_status: i32) -> Result<String, String> {
    let mut text = String::new();
    loop {
        match chars.next() {
            Some(c) if c == quote => return Ok(text),
            Some('\\') if quote == '"' => text.extend(chars.next()),
            Some('$') if quote == '"' => text += &variable(&name_after_dollar(chars), last_status),
            Some(c) => text.push(c),
            None => return Err(format!("a {quote} is not closed")),
        }
    }
}

/// Split a line into tokens. A space ends a word, except inside quotes. A
/// backslash keeps the next character as it is. | < > >> & are tokens of
/// their own, even with no spaces around them. # starts a comment.
fn split_words(line: &str, last_status: i32) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    let mut in_word = false; // true once the word has begun, even as '' (an empty word)
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if matches!(c, ' ' | '\t' | '|' | '<' | '>' | '&' | '#') {
            if in_word {
                tokens.push(Token::Word(std::mem::take(&mut word)));
                in_word = false;
            }
            if c == '#' {
                break;
            }
            tokens.extend(operator(c, &mut chars));
            continue;
        }
        match c {
            '\'' | '"' => word += &read_quoted(c, &mut chars, last_status)?,
            '\\' => word.extend(chars.next()),
            '$' => {
                let value = variable(&name_after_dollar(&mut chars), last_status);
                if value.is_empty() {
                    continue; // an empty variable is no word at all
                }
                word += &value;
            }
            _ => word.push(c),
        }
        in_word = true;
    }
    if in_word {
        tokens.push(Token::Word(word));
    }
    Ok(tokens)
}

/// Read the name after a $: letters, digits and _, or a single ?.
fn name_after_dollar(chars: &mut Chars) -> String {
    if chars.peek() == Some(&'?') {
        chars.next();
        return "?".into();
    }
    let mut name = String::new();
    while let Some(&c) = chars.peek() {
        if !(c.is_ascii_alphanumeric() || c == '_') {
            break;
        }
        name.push(c);
        chars.next();
    }
    name
}

/// One program of a pipeline: its words, and where its input and output go.
#[derive(Default)]
struct Stage {
    words: Vec<String>,
    input: Option<String>,
    output: Option<String>,
    append: bool,
}

/// Turn tokens into the programs of a pipeline (a | b | c).
fn parse(tokens: Vec<Token>) -> Result<Vec<Stage>, String> {
    let mut stages = vec![Stage::default()];
    let mut tokens = tokens.into_iter();
    while let Some(token) = tokens.next() {
        let stage = stages.last_mut().unwrap();
        match token {
            Token::Word(word) => stage.words.push(word),
            Token::Pipe => stages.push(Stage::default()),
            Token::Background => return Err("& goes at the end of the line".into()),
            redirect => {
                let Some(Token::Word(file)) = tokens.next() else {
                    return Err("a file name must follow < > >>".into());
                };
                if redirect == Token::From {
                    stage.input = Some(file);
                } else {
                    stage.output = Some(file);
                    stage.append = redirect == Token::Append;
                }
            }
        }
    }
    if stages.iter().any(|stage| stage.words.is_empty()) {
        return Err("a program is missing around |".into());
    }
    Ok(stages)
}

/// Find a program: a name with a / is used as it is; any other name is
/// looked for in each folder of PATH, in order. The first file there that
/// may be run (it has an x bit) is the one.
fn find_program(name: &str) -> Option<String> {
    if name.contains('/') {
        return Some(name.to_string());
    }
    let path = std::env::var("PATH").unwrap_or_default();
    for folder in path.split(':') {
        let candidate = format!("{folder}/{name}");
        if let Ok(meta) = std::fs::metadata(&candidate)
            && meta.is_file()
            && meta.permissions().mode() & 0o111 != 0
        {
            return Some(candidate);
        }
    }
    None
}

/// Join a program's input and output: input from a file (<), else from the
/// last program's pipe, else the terminal; output to a file (> or >>), else
/// into a new pipe if another program follows, else the terminal.
fn connect(
    command: &mut Command,
    stage: &Stage,
    previous: Option<ChildStdout>,
    last: bool,
) -> Result<(), String> {
    let failed = |file: &str, e: io::Error| format!("{file}: {}", error_text(&e));
    if let Some(file) = &stage.input {
        command.stdin(File::open(file).map_err(|e| failed(file, e))?);
    } else if let Some(pipe) = previous {
        command.stdin(pipe);
    }
    if let Some(file) = &stage.output {
        let mut options = OpenOptions::new();
        options.write(true).create(true).append(stage.append).truncate(!stage.append);
        command.stdout(options.open(file).map_err(|e| failed(file, e))?);
    } else if !last {
        command.stdout(Stdio::piped());
    }
    Ok(())
}

/// Start one program of a pipeline.
fn start(
    stage: &Stage,
    previous: Option<ChildStdout>,
    last: bool,
    group: i32,
    background: bool,
) -> Result<Child, String> {
    let name = &stage.words[0];
    let program = find_program(name).ok_or(format!("{name}: not found"))?;
    let mut command = Command::new(program);
    command.arg0(name).args(&stage.words[1..]);
    connect(&mut command, stage, previous, last)?;
    // Every program of the line goes into one process group: the first
    // one's pid is the group's number (0 here means "a new group").
    command.process_group(group);
    unsafe {
        command.pre_exec(move || child_setup(group, !background));
    }
    command.spawn().map_err(|e| format!("{name}: {}", error_text(&e)))
}

/// Start the stages of a line, each one reading what the one before it
/// writes. Gives their process numbers, and their process group: the
/// first one's number.
fn start_all(stages: &[Stage], background: bool) -> (Vec<i32>, i32) {
    let mut pids = Vec::new();
    let mut group = 0;
    let mut previous: Option<ChildStdout> = None; // the read end of the last pipe
    for (i, stage) in stages.iter().enumerate() {
        let last = i + 1 == stages.len();
        match start(stage, previous.take(), last, group, background) {
            Ok(mut child) => {
                previous = child.stdout.take();
                pids.push(child.id() as i32);
                if group == 0 {
                    group = child.id() as i32;
                }
            }
            Err(text) => {
                eprintln!("sh: {text}");
                break;
            }
        }
    }
    (pids, group)
}

/// The exit status a shell reports for a waitpid status word: the
/// program's own, or 128 + the signal that ended it.
fn exit_status(status: i32) -> i32 {
    if status & 0x7f == 0 { (status >> 8) & 0xff } else { 128 + (status & 0x7f) }
}

/// Runs in the new process, before its program starts. A job in front
/// takes the terminal itself, at once, so that it cannot read from it
/// before the shell has handed it over (it would be stopped for that).
/// Then each signal the shell ignores gets its default action back: a
/// signal that is ignored stays ignored when a new program starts.
fn child_setup(group: i32, in_front: bool) -> io::Result<()> {
    if in_front {
        let group = if group == 0 { std::process::id() as i32 } else { group };
        let _ = set_foreground(2, group); // 2: the error output, still the terminal
    }
    for signal in [SIGINT, SIGQUIT, SIGTSTP, SIGTTIN, SIGTTOU] {
        default_signal(signal);
    }
    Ok(())
}

/// A job: a pipeline the shell has put aside, in the background or stopped.
struct Job {
    number: usize,
    group: i32,
    pids: Vec<i32>,
    text: String,
    stopped: bool,
}

/// What the shell keeps from one line to the next.
struct Shell {
    last_status: i32,
    jobs: Vec<Job>,
}

impl Shell {
    /// The built-in commands, which change the shell itself and so cannot
    /// be programs of their own. None if `words` is not one of them.
    fn builtin(&mut self, words: &[String]) -> Option<i32> {
        let status = match words[0].as_str() {
            "cd" => {
                let home = std::env::var("HOME").unwrap_or("/".into());
                let dir = words.get(1).unwrap_or(&home);
                match std::env::set_current_dir(dir) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("cd: {dir}: {}", error_text(&e));
                        1
                    }
                }
            }
            "pwd" => {
                println!("{}", std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default());
                0
            }
            "exit" => {
                std::process::exit(words.get(1).and_then(|n| n.parse().ok()).unwrap_or(self.last_status))
            }
            "export" => {
                for pair in &words[1..] {
                    if let Some((name, value)) = pair.split_once('=') {
                        // Safe here: the shell runs no threads that read the environment.
                        unsafe { std::env::set_var(name, value) };
                    }
                }
                0
            }
            "jobs" => self.list_jobs(),
            "fg" => self.foreground(words),
            _ => return None,
        };
        Some(status)
    }

    /// Start every program of the pipeline, joined by pipes, and wait for
    /// them (unless `background`). Gives the exit status of the last one.
    fn run(&mut self, stages: Vec<Stage>, background: bool, text: &str) -> i32 {
        if stages.len() == 1
            && let Some(status) = self.builtin(&stages[0].words)
        {
            return status;
        }
        let (pids, group) = start_all(&stages, background);
        if pids.is_empty() {
            return 127;
        }
        let job = Job { number: self.next_job_number(), group, pids, text: text.to_string(), stopped: false };
        if background {
            println!("[{}] {}", job.number, job.group);
            self.jobs.push(job);
            return 0;
        }
        self.wait_in_front(job)
    }

    /// The smallest job number not in use.
    fn next_job_number(&self) -> usize {
        (1..).find(|n| self.jobs.iter().all(|job| job.number != *n)).unwrap()
    }

    /// Give the terminal to the job's process group, wait until its
    /// programs end or are stopped (Ctrl-Z), and take the terminal back.
    /// Gives the exit status of the last program.
    fn wait_in_front(&mut self, mut job: Job) -> i32 {
        let _ = set_foreground(0, job.group);
        let mut status = 0;
        while let Some(&pid) = job.pids.first() {
            let Ok((_, word)) = waitpid(pid, WUNTRACED) else {
                job.pids.remove(0);
                continue;
            };
            if word & 0xff == 0x7f {
                job.stopped = true; // stopped, not ended: keep it as a job
                break;
            }
            job.pids.remove(0);
            status = exit_status(word);
        }
        let _ = set_foreground(0, std::process::id() as i32);
        if job.stopped {
            println!("\n[{}] stopped: {}", job.number, job.text);
            self.jobs.push(job);
            return 128 + SIGTSTP;
        }
        if status == 128 + SIGINT {
            println!(); // the terminal echoed ^C, with no new line after it
        }
        status
    }

    /// jobs: list the jobs put aside.
    fn list_jobs(&self) -> i32 {
        for job in &self.jobs {
            let state = if job.stopped { "stopped" } else { "running" };
            println!("[{}] {state}: {}", job.number, job.text);
        }
        0
    }

    /// fg [N]: bring job N (or the newest) back to the front, waking it if
    /// it was stopped, and wait for it.
    fn foreground(&mut self, words: &[String]) -> i32 {
        let wanted: Option<usize> = words.get(1).and_then(|n| n.trim_start_matches('%').parse().ok());
        let found = match wanted {
            Some(n) => self.jobs.iter().position(|job| job.number == n),
            None if self.jobs.is_empty() => None,
            None => Some(self.jobs.len() - 1),
        };
        let Some(i) = found else {
            eprintln!("fg: no such job");
            return 1;
        };
        let mut job = self.jobs.remove(i);
        println!("{}", job.text);
        if job.stopped {
            job.stopped = false;
            let _ = kill(-job.group, SIGCONT); // to every process of the group
        }
        self.wait_in_front(job)
    }

    /// Collect the programs of jobs put aside that have ended, and say
    /// which jobs are done (or have stopped).
    fn collect_jobs(&mut self) {
        while let Ok((pid, word)) = waitpid(-1, WNOHANG | WUNTRACED) {
            if pid <= 0 {
                break;
            }
            let Some(job) = self.jobs.iter_mut().find(|job| job.pids.contains(&pid)) else { continue };
            if word & 0xff == 0x7f {
                job.stopped = true;
                println!("[{}] stopped: {}", job.number, job.text);
                continue;
            }
            job.pids.retain(|p| *p != pid);
            if job.pids.is_empty() {
                println!("[{}] done: {} ({})", job.number, job.text, describe_status(word));
            }
        }
        self.jobs.retain(|job| !job.pids.is_empty());
    }

    /// Set the shell up to share the terminal with its jobs: the shell's
    /// own process group is in front, and the keyboard's signals (Ctrl-C,
    /// Ctrl-\, Ctrl-Z) and the terminal's stop signals do nothing to it.
    fn share_terminal(&self) {
        for signal in [SIGINT, SIGQUIT, SIGTSTP, SIGTTIN, SIGTTOU] {
            ignore_signal(signal);
        }
        let _ = set_foreground(0, std::process::id() as i32);
    }
}

/// The prompt: the folder we are in (home written as ~), then # for root
/// or $ for anyone else.
fn prompt() -> String {
    let dir = std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    let dir = match dir.strip_prefix(&home) {
        Some(rest) if !home.is_empty() && home != "/" && (rest.is_empty() || rest.starts_with('/')) => {
            format!("~{rest}")
        }
        _ => dir,
    };
    let root = std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0);
    format!("{dir} {} ", if root { '#' } else { '$' })
}

/// Show the prompt and read one line, without its end. When the input
/// has ended, the shell ends too, with the last command's exit status.
fn read_command(last_status: i32) -> String {
    print!("{}", prompt());
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) => std::process::exit(last_status), // the input has ended
        Ok(_) => line.trim_end_matches(['\n', '\r']).to_string(),
        Err(e) => {
            eprintln!("sh: {}", error_text(&e));
            std::process::exit(1);
        }
    }
}

/// Start here: read a line, split it, start it, and wait; for ever.
pub fn main() {
    let mut shell = Shell { last_status: 0, jobs: Vec::new() };
    shell.share_terminal();
    loop {
        shell.collect_jobs();
        let line = read_command(shell.last_status);
        let mut tokens = match split_words(&line, shell.last_status) {
            Ok(tokens) => tokens,
            Err(text) => {
                eprintln!("sh: {text}");
                continue;
            }
        };
        if tokens.is_empty() {
            continue;
        }
        let background = tokens.last() == Some(&Token::Background);
        if background {
            tokens.pop();
        }
        match parse(tokens) {
            Ok(stages) => {
                shell.last_status = shell.run(stages, background, line.trim().trim_end_matches('&').trim())
            }
            Err(text) => eprintln!("sh: {text}"),
        }
    }
}
