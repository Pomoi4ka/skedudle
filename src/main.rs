use teloxide::{prelude::*, types::User, requests::*, payloads::*};
use std::collections::{BinaryHeap};
use tokio::time::{Duration, Instant, sleep, sleep_until};
use tokio::sync::mpsc::{self, Sender, Receiver};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Clone)]
#[derive(Eq)]
#[derive(PartialEq)]
#[derive(Debug)]
struct Reminder {
    user: UserId,
    message: String,
    firetime: Instant
}

impl Reminder {
    async fn remind(&self, bot: &Bot) -> Result<(), Error> {
        bot.send_message(self.user, format!("Reminder fired: {}", self.message)).await?;
        Ok(())
    }
}

enum Command {
    Error(UserId, String),
    Remind(Reminder),
}

impl PartialOrd for Reminder {
    fn partial_cmp(&self, other: &Reminder) -> Option<std::cmp::Ordering> {
        Some(self.firetime.partial_cmp(&other.firetime)?.reverse())
    }
}

impl Ord for Reminder {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.firetime.cmp(&other.firetime).reverse()
    }
}

fn parse_duration(duration: &str) -> Option<Duration> {
    let mut d = Duration::ZERO;
    let parts: Vec<_> = duration.split_inclusive(|x: char| !x.is_digit(10)).collect();
    for part in parts {
        let (num, suffix) = part.split_at(part.len() - 1);
        let num = num.parse();
        if num.is_err() {
            return None
        }
        let num = num.unwrap();
        match suffix {
            "s" => d += Duration::from_secs(num),
            "m" => d += Duration::from_secs(num * 60),
            "h" => d += Duration::from_secs(num * 60 * 60),
            "d" => d += Duration::from_secs(num * 60 * 60 * 24),
            "w" => d += Duration::from_secs(num * 60 * 60 * 24 * 7),
            &_ => return None
        }
    }
    if d == Duration::ZERO { None } else { Some(d) }
}

async fn add_reminder(tx: &Sender<Command>, uid: UserId, duration: &str, message: String) {
    if let Some(dur) = parse_duration(duration) {
        tx.send(Command::Remind(Reminder {
            user: uid,
            firetime: Instant::now() + dur,
            message
        })).await.unwrap();
    } else {
        tx.send(Command::Error(uid, format!("Invalid duration format: {duration}"))).await.unwrap();
    }
}

async fn remind(bot: &Bot, user: &User, tx: &Sender<Command>, args: &Vec<&str>) -> Vec<JsonRequest<SendMessage>> {
    let mut reqs = vec![];
    match args[..] {
        ["after", duration, ..] => {
            add_reminder(tx, user.id, duration, args[2..].join(" ")).await;
        },
        ["test"] => reqs.push(bot.send_message(user.id, "Test")),
        _ => {}
    }
    reqs.push(bot.send_message(user.id, "Scheduling is not implemented"));
    reqs
}

async fn text_message(bot: Bot, user: User, tx: Sender<Command>, message_text: String) -> Result<(), Error> {
    let mut iter = message_text.split(' ').filter(|x| !x.is_empty());
    let command = iter.next().ok_or("Empty command")?;
    let args: Vec<_> = iter.collect();

    for msg in match command {
        "/remind" => remind(&bot, &user, &tx, &args).await,
        _ => vec![bot.send_message(user.id, format!("Unknown command: {command}"))]
    } { msg.await?; }

    Ok(())
}

async fn sleep_for_reminder(reminders: &BinaryHeap<Reminder>) {
    if let Some(reminder) = reminders.peek() {
        sleep_until(reminder.firetime).await;
    } else {
        sleep(Duration::MAX).await;
    }
}

async fn reminder_loop(bot: &Bot, reminders: &mut BinaryHeap<Reminder>, cmd_rx: &mut Receiver<Command>) {
    tokio::select! {
        _ = sleep_for_reminder(&reminders) => {
            let _ = reminders.pop().unwrap().remind(&bot).await;
        },
        Some(resp) = cmd_rx.recv() => {
            match resp {
                Command::Remind(reminder) => reminders.push(reminder),
                Command::Error(user, err) => {
                    let _ = bot.send_message(user, format!("Error occured: {}", err)).await;
                },
            }
        }
    }
}

#[tokio::main]
async fn main() {
    pretty_env_logger::init();

    let bot = Bot::from_env();
    let schema = Update::filter_message()
        .filter_map(|update: Update| update.from().cloned())
        .branch(Message::filter_text().endpoint(text_message));

    let (cmd_tx, mut cmd_rx) = mpsc::channel::<Command>(100);

    {
        let bot = bot.clone();
        tokio::spawn(async move {
            let mut reminders = BinaryHeap::new();
            loop {
                reminder_loop(&bot, &mut reminders, &mut cmd_rx).await;
            }
        });
    }

    Dispatcher::builder(bot, schema)
        .dependencies(dptree::deps![cmd_tx.clone()])
        .enable_ctrlc_handler()
        .build()
        .dispatch()
        .await;
}
