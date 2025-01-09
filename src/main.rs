use teloxide::{prelude::*, types::User, requests::*, payloads::*};
use std::collections::{BinaryHeap};
use std::sync::{Arc, Mutex};
use tokio::time::{Duration, Instant, sleep};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug)]
#[derive(Clone)]
struct Shared<T>(Arc<Mutex<T>>);

impl<T> Shared<T> {
    fn new(item: T) -> Self {
        Self(Arc::new(Mutex::new(item)))
    }

    fn with_deref<F, R>(&self, f: F) -> R
        where F: Fn(&mut T) -> R,
    {
        f(&mut self.0.lock().unwrap())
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

#[derive(Clone)]
#[derive(Default)]
#[derive(Debug)]
struct Context {
    reminder: BinaryHeap<Reminder>
}

impl Context {
    fn add_reminder(&mut self, uid: UserId, time: &str, message: String) {
        println!("trying to add reminder with time {time} and message '{message}'");
    }

    fn schedule(&mut self, bot: &Bot, user: &User, args: &Vec<&str>) -> Vec<JsonRequest<SendMessage>> {
        let mut reqs = vec![];
        match args[..] {
            ["after", time, ..] => {
                self.add_reminder(user.id, time, args[2..].join(" "));
                reqs.push(bot.send_message(user.id, "Reminder is set"))
            },
                ["test"] => reqs.push(bot.send_message(user.id, "Test")),
            _ => {}
        }
        reqs.push(bot.send_message(user.id, "Scheduling is not implemented"));
        reqs
    }
}

async fn text_message(bot: Bot, user: User, ctx: Shared<Context>, message_text: String) -> Result<(), Error> {
    let mut iter = message_text.split(' ').filter(|x| !x.is_empty());
    let command = iter.next().ok_or("Empty command")?;
    let args: Vec<_> = iter.collect();

    for msg in match command {
        "schedule" => ctx.with_deref(|x| x.schedule(&bot, &user, &args)),
        _ => vec![bot.send_message(user.id, format!("Unknown command: {command}"))]
    } { msg.await?; }

    Ok(())
}

#[tokio::main]
async fn main() {
    pretty_env_logger::init();

    let bot = Bot::from_env();
    let schema = Update::filter_message()
        .filter_map(|update: Update| update.from().cloned())
        .branch(
            Message::filter_text().endpoint(text_message),
        );

    let ctx = Shared::new(Context::default());

    Dispatcher::builder(bot, schema)
        .dependencies(dptree::deps![ctx])
        .enable_ctrlc_handler()
        .build()
        .dispatch()
        .await;
}
