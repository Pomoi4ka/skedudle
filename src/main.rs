use teloxide::{prelude::*, types::User, requests::*, payloads::*};
use std::collections::{BinaryHeap};
use tokio::time::{Duration, Instant, sleep, sleep_until};
use tokio::sync::mpsc::{self, Sender, Receiver};
use regex::Regex;
use std::str::FromStr;
use chrono::prelude::*;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug)]
struct Time {
    day: Option<u32>,
    month: Option<u32>,
    hour: u32,
    minute: u32,
    second: Option<u32>,
}

impl Time {
    fn to_duration_from_now(&self) -> Result<Duration, &'static str> {
        let now = Local::now();
        let year = now.year();
        let day = self.day.unwrap_or(now.day());
        let month = self.month.unwrap_or(now.month());
        let second = self.second.unwrap_or(0); // Default to 0 if not provided

        let dt = Local.with_ymd_and_hms(year, month, day, self.hour, self.minute, second).unwrap();
        let dt = (dt - Local::now()).num_seconds();
        Ok(if dt < 0 {
            Duration::ZERO
        } else {
            Duration::from_secs(dt.try_into().unwrap())
        })
    }
}

impl FromStr for Time {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Define the regex pattern
        let re = Regex::new(r"^(?:(\d{1,2})\.(\d{1,2})_)?(\d{1,2}):(\d{1,2})(?::(\d{1,2}))?$").unwrap();
        // Match the input string against the regex
        if let Some(caps) = re.captures(s) {
            let day = caps.get(1).map(|m| m.as_str().parse::<u32>().unwrap());
            let month = caps.get(2).map(|m| m.as_str().parse::<u32>().unwrap());
            let hour = caps[3].parse::<u32>().map_err(|_| "Invalid hour")?;
            let minute = caps[4].parse::<u32>().map_err(|_| "Invalid minute")?;
            let second = caps.get(5).map(|m| m.as_str().parse::<u32>().unwrap());

            Ok(Time { day, month, hour, minute, second })
        } else {
            Err("Invalid time format")
        }
    }
}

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

async fn add_reminder(tx: &Sender<Command>, uid: UserId, duration: Instant, message: String) {
    tx.send(Command::Remind(Reminder {
        user: uid,
        firetime: duration,
        message
    })).await.unwrap();
}

async fn remind(bot: &Bot, user: &User, tx: &Sender<Command>, args: &Vec<&str>) -> Vec<JsonRequest<SendMessage>> {
    let mut reqs = vec![];
    match args[..] {
        ["after", duration, ..] => {
            if let Some(dur) = parse_duration(duration) {
                add_reminder(tx, user.id, Instant::now() + dur, args[2..].join(" ")).await;
            } else {
                tx.send(Command::Error(user.id, format!("Invalid duration format: {duration}"))).await.unwrap();
            }
        },
        ["at", time, ..] => {
            match Time::from_str(time) {
                Ok(time) => {
                    match time.to_duration_from_now() {
                        Ok(dur) => add_reminder(tx, user.id, Instant::now() + dur, args[2..].join(" ")).await,
                        Err(err) => tx.send(Command::Error(user.id, format!("Failed to get duration: {err}"))).await.unwrap(),
                    }
                },
                Err(e) => tx.send(Command::Error(user.id, format!("Invalid time format: {time}: {e}"))).await.unwrap(),
            }
        },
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
