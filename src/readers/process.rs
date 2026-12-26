//! The process of an external reader.

use std::{
    io::{BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    time::{Duration, Instant},
};

use crossbeam_channel::{Receiver, RecvTimeoutError, bounded};

use super::{
    ReaderError,
    message::{self, Answer, Question},
};
use crate::workspace::ReaderCommand;

/// How long a reader can take to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long it can take to read a module, which it may have to download a repository for.
const READING_PATIENCE: Duration = Duration::from_secs(60);

/// How long a reader can take to stop once it was asked to.
const NOTICE: Duration = Duration::from_secs(3);

pub struct Process {
    child: Child,
    /// `None` once it was asked to stop.
    questions: Option<ChildStdin>,
    /// What it answers, or why that cannot be read.
    answers: Receiver<Result<Answer, String>>,
    asked: i64,
}

impl Process {
    pub fn start(command: &ReaderCommand) -> Result<Self, ReaderError> {
        if command.executable.trim().is_empty() {
            return Err(ReaderError::NoExecutable);
        }
        let mut process = Command::new(&command.executable);
        process
            .args(command.arguments.iter().flatten())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if let Some(directory) = &command.working_dir {
            process.current_dir(directory);
        }
        let mut child = process
            .spawn()
            .map_err(|error| ReaderError::CannotStart(error.to_string()))?;
        let questions = child.stdin.take();
        let output = child.stdout.take().expect("the output is a pipe");
        let (sender, answers) = bounded(1);
        // A pipe can only be waited for without end, so that is for a thread to do.
        std::thread::Builder::new()
            .name("reader".into())
            .spawn(move || {
                let mut output = BufReader::new(output);
                loop {
                    let answer = rmp_serde::from_read::<_, (u8, Answer)>(&mut output);
                    let answer = answer
                        .map(|(_, answer)| answer)
                        .map_err(|error| error.to_string());
                    let is_last = answer.is_err();
                    if sender.send(answer).is_err() || is_last {
                        return;
                    }
                }
            })
            .map_err(|error| ReaderError::CannotStart(error.to_string()))?;
        Ok(Self {
            child,
            questions,
            answers,
            asked: 0,
        })
    }

    /// Asks something and waits for the answer. After an error there is no use in asking more.
    pub fn ask(&mut self, question: &Question<'_>) -> Result<Answer, ReaderError> {
        self.asked += 1;
        let patience = match question {
            Question::Read(_) => READING_PATIENCE,
            Question::List(_) | Question::Spec(..) => PATIENCE,
        };
        let deadline = Instant::now() + patience;
        // Why nothing can be written shows in what there is, or is not, to read.
        if let Some(questions) = &mut self.questions {
            let _ = questions
                .write_all(&question.encode(self.asked))
                .and_then(|()| questions.flush());
        }
        loop {
            match self.answers.recv_deadline(deadline) {
                Ok(Ok(answer)) if answer.request_id == self.asked => return Ok(answer),
                // An answer to something else.
                Ok(Ok(_)) => {}
                Ok(Err(error)) => return Err(ReaderError::NoReader(error)),
                Err(RecvTimeoutError::Timeout) => {
                    let error = format!("it didn't answer within {} seconds", patience.as_secs());
                    return Err(ReaderError::NoReader(error));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(ReaderError::NoReader("it stopped".into()));
                }
            }
        }
    }
}

impl Drop for Process {
    /// Asks the process to stop, and makes it if it does not.
    fn drop(&mut self) {
        if let Some(mut questions) = self.questions.take() {
            let _ = questions.write_all(&message::close());
        }
        let deadline = Instant::now() + NOTICE;
        while Instant::now() < deadline {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
