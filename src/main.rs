use teloxide::{prelude::*, types::User, requests::*, payloads::*};
use std::collections::{BinaryHeap};
use tokio::time::{Duration, Instant, sleep};
use tokio::sync::mpsc::{self, Sender};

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

enum Command {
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

async fn add_reminder(tx: &Sender<Command>, uid: UserId, time: &str, message: String) {
    tx.send(Command::Remind(Reminder {
        user: uid,
        firetime: Instant::now(),
        message
    })).await.unwrap();
}

async fn schedule(bot: &Bot, user: &User, tx: &Sender<Command>, args: &Vec<&str>) -> Vec<JsonRequest<SendMessage>> {
    let mut reqs = vec![];
    match args[..] {
        ["after", time, ..] => {
            add_reminder(tx, user.id, time, args[2..].join(" ")).await;
            reqs.push(bot.send_message(user.id, "Reminder is set"))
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
        "schedule" => schedule(&bot, &user, &tx, &args).await,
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

    let (cmd_tx, mut cmd_rx) = mpsc::channel::<Command>(100);

    tokio::spawn(async move {
        while let Some(resp) = cmd_rx.recv().await {
            match resp {
                Command::Remind(Reminder {
                    user,
                    firetime,
                    message
                }) => println!("tried to add reminder for user {user} with message {message}"),
            }
        }
    });

    Dispatcher::builder(bot, schema)
        .dependencies(dptree::deps![cmd_tx.clone()])
        .enable_ctrlc_handler()
        .build()
        .dispatch()
        .await;
}
