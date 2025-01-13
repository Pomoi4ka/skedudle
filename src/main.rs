use teloxide::{prelude::*, types::User, requests::*, payloads::*};
use std::collections::{BinaryHeap, HashMap};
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

#[derive(Clone)]
struct Counter {
    user: UserId,
    name: String,
    description: String,
    count: i64,
}

enum Event {
    CreateCounter(Counter),
    Remind(Reminder),
    Inc(UserId, String),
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

struct EventCtx<'a> {
    bot: &'a Bot,
    user: &'a User,
    tx: &'a Sender<Event>,
    args: &'a Vec<&'a str>
}

impl<'a> EventCtx<'a> {
    async fn send_message(&self, message: String) {
        let _ = self.bot.send_message(self.user.id, message).await;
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

async fn add_reminder(tx: &Sender<Event>, uid: UserId, duration: Instant, message: String) {
    tx.send(Event::Remind(Reminder {
        user: uid,
        firetime: duration,
        message
    })).await.unwrap();
}

async fn remind(ctx: EventCtx<'_>) {
    match ctx.args[..] {
        ["after", duration, ..] => {
            if let Some(dur) = parse_duration(duration) {
                add_reminder(ctx.tx, ctx.user.id, Instant::now() + dur, ctx.args[2..].join(" ")).await;
            } else {
                ctx.send_message(format!("Invalid duration format: {duration}")).await;
            }
        },
        ["at", time, ..] => {
            match Time::from_str(time) {
                Ok(time) => {
                    match time.to_duration_from_now() {
                        Ok(dur) => add_reminder(ctx.tx, ctx.user.id, Instant::now() + dur, ctx.args[2..].join(" ")).await,
                        Err(err) => ctx.send_message(format!("Failed to get duration: {err}")).await,
                    }
                },
                Err(e) => ctx.send_message(format!("Invalid time format: {time}: {e}")).await,
            }
        },
        [inv, ..] => ctx.send_message(format!("Invalid syntax: {inv}")).await,
        [] => ctx.send_message("Event syntax: at <time> <message> | after <duration> <message>".to_string()).await,
    }
}

async fn new_counter(ctx: EventCtx<'_>) {
    match ctx.args[..] {
        [name] |
        [name, ..] =>
            ctx.tx.send(Event::CreateCounter(Counter {
                user: ctx.user.id,
                name: name.to_string(),
                description: ctx.args[1..].join(" "),
                count: 0
            })).await.unwrap(),
        [] => {
            let _ = ctx.send_message("Counter should have at least name".to_string()).await;
        },
    };
}

async fn text_message(bot: Bot, user: User, tx: Sender<Event>, message_text: String) -> Result<(), Error> {
    let mut iter = message_text.split(' ').filter(|x| !x.is_empty());
    let command = iter.next().ok_or("Empty command")?;
    let args: Vec<_> = iter.collect();

    let command_ctx = EventCtx {
        bot: &bot,
        user: &user,
        tx: &tx,
        args: &args
    };
    match &command[0..1] {
        "/" => match command {
            "/remind" => remind(command_ctx).await,
            "/createcounter" => new_counter(command_ctx).await,
            _ => command_ctx.send_message(format!("Unknown command: {command}")).await
        },
        "!" => tx.send(Event::Inc(user.id, command[1..].to_string())).await.unwrap(),
        &_ => command_ctx.send_message(format!("Unknown prefix: {}", &command[0..1])).await
    }

    Ok(())
}

async fn sleep_for_reminder(reminders: &BinaryHeap<Reminder>) {
    if let Some(reminder) = reminders.peek() {
        sleep_until(reminder.firetime).await;
    } else {
        sleep(Duration::MAX).await;
    }
}

struct ReminderCtx<'a> {
    bot: Bot,
    // TODO: move reminders and counters to a User structure (and remove userid from Reminder and Counter)
    reminders: BinaryHeap<Reminder>,
    counters: HashMap<String, Counter>,
    rx: &'a mut Receiver<Event>
}

impl<'a> ReminderCtx<'a> {
    async fn send_message(&self, id: UserId, message: &str) {
        let _ = self.bot.send_message(id, message).await;
    }
}

async fn reminder_loop(ctx: &mut ReminderCtx<'_>) {
    tokio::select! {
        _ = sleep_for_reminder(&ctx.reminders) => {
            let _ = ctx.reminders.pop().unwrap().remind(&ctx.bot).await;
        },
        Some(resp) = ctx.rx.recv() => {
            match resp {
                Event::Inc(user, name) => {
                    if let Some(counter) = ctx.counters.get(&name) {
                        ctx.send_message(user, &format!("{name}: {}", counter.count + 1).to_string()).await;
                        ctx.counters.get_mut(&name).unwrap().count += 1;
                    } else {
                        ctx.send_message(user, &format!("No such counter {name}").to_string()).await;
                    }
                },
                Event::CreateCounter(counter) => {
                    ctx.send_message(counter.user, "Counter added.").await;
                    ctx.counters.insert(counter.name.clone(), counter);
                },
                Event::Remind(reminder) => {
                    ctx.send_message(reminder.user, "Reminder added.").await;
                    ctx.reminders.push(reminder)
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

    let (cmd_tx, mut cmd_rx) = mpsc::channel::<Event>(100);

    {
        let bot = bot.clone();
        tokio::spawn(async move {
            let mut ctx = ReminderCtx {
                bot,
                reminders: BinaryHeap::new(),
                counters: HashMap::new(),
                rx: &mut cmd_rx,
            };
            loop {
                reminder_loop(&mut ctx).await;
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
