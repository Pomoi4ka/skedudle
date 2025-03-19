use teloxide::{prelude::*, requests::*, types::{
    Chat, BotCommand, InlineKeyboardButton,
    InlineKeyboardMarkup, ParseMode, MessageId,
}, utils::html::*};
use std::collections::{BinaryHeap, HashMap};
use tokio::time::{Duration, Instant, sleep, sleep_until};
use tokio::sync::mpsc::{self, Sender, Receiver};
use std::sync::Arc;
use rusqlite::{Connection, params};
use tokio::sync::Mutex;
use scraper::{Html, Selector};
use std::str::FromStr;

mod time;
mod events;
mod reminder;
use time::*;
use events::*;
use reminder::*;

type Error = Box<dyn std::error::Error + Send + Sync>;

const RETRIES: u32 = 5;

struct Fmt<T>(T);

#[derive(Clone, Eq, PartialEq)]
struct Counter {
    name: String,
    description: String,
    count: i64,
}

#[deny(dead_code)]
enum CommandEnums {
    Reminders,
    Remind,
    NewCounter,
    Counters,
    ActiveReminders,
    RemoveCounter,
    ScheduleSubscribe,
    ScheduleUnsubscribe,
    Schedule,
    DismissAll,
    Start
}

impl Commands<'_> {
    fn init() -> Arc<Self> {
        Arc::new(Self{
            commands: HashMap::from([
                ("/start",               (CommandEnums::Start,                "List of commands")),
                ("/dismissall",          (CommandEnums::DismissAll,           "Dismiss all acitive reminders")),
                ("/activereminders",     (CommandEnums::ActiveReminders,      "List reminders that wasn't dismissed")),
                ("/reminders",           (CommandEnums::Reminders,            "List active reminders")),
                ("/remind",              (CommandEnums::Remind,               "Create reminder")),
                ("/createcounter",       (CommandEnums::NewCounter,           "Create a new counter")),
                ("/counters",            (CommandEnums::Counters,             "List counters")),
                ("/removecounter",       (CommandEnums::RemoveCounter,        "Remove counter by name")),
                ("/schedulesubscribe",   (CommandEnums::ScheduleSubscribe,    "Subscribe for schedule updates")),
                ("/scheduleunsubscribe", (CommandEnums::ScheduleUnsubscribe,  "Unsubscribe for schedule updates")),
                ("/schedule",            (CommandEnums::Schedule,             "Send current schedule")),
            ])
        })
    }

    async fn set_commands(&self, bot: &Bot) {
        let _ = bot.set_my_commands(self.commands.iter().map(|(k, v)| BotCommand::new(*k, v.1))).await;
    }
}

struct Commands<'a> {
    commands: HashMap<&'a str, (CommandEnums, &'a str)>,
}

async fn checkout_schedule(ctx: &mut ReminderCtx<'_>) -> Option<Vec<String>> {
    let sched = format_schedule(&fetch_schedule().await.ok()?);
    let diff = sched.iter()
        .filter(|x| ctx.schedule.iter().all(|y| &y != x))
        .map(|x| x.clone()).collect::<Vec<_>>();
    ctx.schedule = sched;
    Some(diff)
}

async fn callback(bot: Bot, q: CallbackQuery, tx: Sender<Event>) -> Result<(), Error> {
    if let Some(ref data) = q.data {
        bot.answer_callback_query(q.id).await?;

        let command: Vec<_> = data.split(":").collect();

        if let Some(message) = q.message {
            match command[..] {
                ["dismiss_btn"] => {
                    tx.send(Event::Dismiss(message.chat().id, message.id())).await.unwrap();
                },
                ["close"] => {
                    bot.edit_message_text(message.chat().id, message.id(), italic("*Closed*"))
                        .parse_mode(ParseMode::Html).await?;
                },
                ["dismiss", page, message_id] => if let Ok(page) = page.parse::<u64>() {
                    if let Some(message_id) = message_id.parse::<i32>().map(|x| MessageId(x)).ok() {
                        tx.send(Event::Dismiss(message.chat().id, message_id)).await.unwrap();
                        tx.send(Event::UpdateKeyboard(KeyboardType::ActiveReminders, message.id(), message.chat().id, page)).await.unwrap();
                    }
                },
                ["remove", page, id] => if let Ok(page) = page.parse::<u64>() {
                    if let Some(id) = id.parse::<u64>().ok() {
                        tx.send(Event::RemoveReminder(id)).await.unwrap();
                        tx.send(Event::UpdateKeyboard(KeyboardType::Reminders, message.id(), message.chat().id, page)).await.unwrap();
                    }
                },
                ["page_active", page] => if let Ok(page) = page.parse::<u64>() {
                    tx.send(Event::UpdateKeyboard(KeyboardType::ActiveReminders, message.id(), message.chat().id, page)).await.unwrap();
                },
                ["page_reminders", page] => if let Ok(page) = page.parse::<u64>() {
                    tx.send(Event::UpdateKeyboard(KeyboardType::Reminders, message.id(), message.chat().id, page)).await.unwrap();
                },
                ["remove_counter", page, counter_name] => if let Ok(page) = page.parse::<u64>() {
                    tx.send(Event::RemoveCounter(message.chat().id, vec![counter_name.to_owned()], false)).await.unwrap();
                    tx.send(Event::UpdateKeyboard(KeyboardType::Counters, message.id(), message.chat().id, page)).await.unwrap();
                },
                ["inc", page, counter_name] => if let Ok(page) = page.parse::<u64>() {
                    tx.send(Event::Inc(message.chat().id, counter_name.to_owned(), false)).await.unwrap();
                    tx.send(Event::UpdateKeyboard(KeyboardType::Counters, message.id(), message.chat().id, page)).await.unwrap();
                },
                _ => {}
            }
        }
    }
    Ok(())
}

impl CommandEnums {
    async fn run(&self, ctx: EventCtx<'_>) {
        match self {
            Self::Start               => send_start(ctx).await,
            Self::Reminders           => ctx.tx.send(Event::Reminders(ctx.chat.id)).await.unwrap(),
            Self::Remind              => remind(ctx).await,
            Self::NewCounter          => new_counter(ctx).await,
            Self::Counters            => list_counters(ctx).await,
            Self::ActiveReminders     => ctx.tx.send(Event::ActiveReminders(ctx.chat.id)).await.unwrap(),
            Self::RemoveCounter       => ctx.tx.send(
                Event::RemoveCounter(ctx.chat.id, ctx.args.iter()
                                     .map(|x| x.to_string()).collect(),
                                     true)).await.unwrap(),
            Self::ScheduleSubscribe   => schedule_subscribe(ctx).await,
            Self::ScheduleUnsubscribe => schedule_unsubscribe(ctx).await,
            Self::Schedule            => ctx.tx.send(Event::Schedule(ctx.chat.id)).await.unwrap(),
            Self::DismissAll          => ctx.tx.send(Event::DismissAll(ctx.chat.id)).await.unwrap(),
        }
    }
}

async fn text_message(bot: Bot, chat: Chat, commands: Arc<Commands<'_>>, tx: Sender<Event>, message_text: String) -> Result<(), Error> {
    let mut iter = message_text.split(' ').filter(|x| !x.is_empty());
    let command = iter.next().ok_or("Empty command")?;
    let args: Vec<_> = iter.collect();

    let command_ctx = EventCtx {
        bot: &bot,
        chat: &chat,
        tx: &tx,
        args: &args,
        commands: &commands,
    };
    match command.chars().next() {
        Some('/') => {
            if let Some(command) = commands.commands.get(command.split("@").next().unwrap()) {
                command.0.run(command_ctx).await;
            } else {
                command_ctx.send_message(format!("❌ Unknown command: {command}")).await;
            }
        },
        Some('!') => tx.send(Event::Inc(chat.id, command[1..].to_string(), true)).await.unwrap(),
        Some(unknown) => {
            if chat.is_private() {
                command_ctx.send_message(format!("❌ Unknown prefix: {}", unknown)).await;
            }
        },
        None => panic!("Should never happen"),
    }

    Ok(())
}

fn format_schedule(sched: &Vec<Vec<String>>) -> Vec<String> {
    sched.iter().enumerate()
        .filter_map(|(y, row)| Some((row.iter().enumerate()
             .filter_map(|(x, col)| col.find("11А").map(|_| x))
             .next()? as i32, y as i32)))
        .map(|(x, y)| {
            let col = x as usize;
            let get_col = |col: usize| sched.iter().skip(y as usize)
                .filter_map(|row| row.iter().enumerate().filter(|(i, _)| *i == col)
                            .map(|(_, c)| c).next())
                .collect::<Vec<_>>();

            let mut last_empty_count = 0;
            let mut rows = vec![];
            for (n, subj) in get_col(0).iter()
                .take_while(|x| x.chars().all(|x| x.is_digit(10)))
                .zip(get_col(col)).skip(1) {
                if n.is_empty() { break; }
                match subj.as_str() {
                    "" => last_empty_count += 1,
                    _ => last_empty_count = 0,
                }
                rows.push(format!("{n}: {subj}"))
            }
            rows[0..rows.len()-last_empty_count].join("\n")
        })
    .collect()
}

async fn remind_subscribers(sched: &Vec<String>, ctx: &ReminderCtx<'_>) -> Result<(), Error> {
    let chats = ctx.db.lock().await
        .prepare("SELECT chat FROM Subscribers")?
        .query_map([], |row| row.get::<usize, i64>(0))?
        .filter_map(|x| x.ok())
        .collect::<Vec<_>>();
    for chat in chats {
        for s in sched {
            ctx.send_message(ChatId(chat), &s).await?;
        }
    }
    Ok(())
}

async fn fetch_schedule() -> Result<Vec<Vec<String>>, Error> {
    let content = reqwest::get("https://docs.google.com/spreadsheets/d/171mznnHQQcnYOxlzmxjoQAstAAvn0438d6j3fbspgGY/edit")
        .await?
        .text()
        .await?;
    let page = Html::parse_document(&content);
    let table_elem = page.select(&Selector::parse("table").unwrap())
        .next().ok_or("No element table")?;
    let mut spantable = vec![];
    for row in table_elem.select(&Selector::parse("tr").unwrap()) {
        let mut cols = vec![];
        for col in row.select(&Selector::parse("td").unwrap()) {
            let text = col.text().map(|x| x.to_string()).collect::<Vec<_>>().join("");
            let colspan = col.attr("colspan").map(|x| x.parse::<usize>().unwrap_or(1)).unwrap_or(1);
            let rowspan = col.attr("rowspan").map(|x| x.parse::<usize>().unwrap_or(1)).unwrap_or(1);
            cols.push((colspan, rowspan, text));
        }
        spantable.push(cols);
    }

    let mut table = vec![];
    let mut spans = HashMap::new();

    for (y, row) in spantable.iter().enumerate() {
        let mut x = 0;
        let mut cols = vec![];
        for (w, h, text) in row {
            (y..y + *h).for_each(|y| {spans.insert((x, y), (w, text));});
            while let Some((w, text)) = spans.remove(&(x, y)) {
                x += w;
                (0..*w).for_each(|_| cols.push(text.clone()));
            }
        }
        table.push(cols);
    }

    if !spans.is_empty() {
        eprintln!("Table looks incorrect: some of the spans are not aligned");
    }

    Ok(table)
}

fn init_db(p: &str) -> Result<Connection, Box<dyn std::error::Error>> {
    let c = Connection::open(p)?;
    c.execute("CREATE TABLE IF NOT EXISTS Reminders (
id INTEGER PRIMARY KEY ASC AUTOINCREMENT,
chat INTEGER NOT NULL,
firetime INTEGER NOT NULL,
period INTEGER,
message TEXT
)", ())?;
    c.execute("CREATE TABLE IF NOT EXISTS ActiveReminders (
message_id INTEGER NOT NULL,
chat INTEGER NOT NULL,
firetime INTEGER NOT NULL,
period INTEGER,
message TEXT,
PRIMARY KEY (message_id, chat)
)", ())?;
    c.execute("CREATE TABLE IF NOT EXISTS Counters (
chat INTEGER NOT NULL,
name TEXT NOT NULL,
count INTEGER NOT NULL DEFAULT 0,
description TEXT DEFAULT NULL,
PRIMARY KEY (chat, name)
)", ())?;
    c.execute("CREATE TABLE IF NOT EXISTS Subscribers (
chat INTEGER NOT NULL PRIMARY KEY
)", ())?;
    Ok(c)
}

#[tokio::main]
async fn main() {
    let bot = Bot::from_env();
    let schema = dptree::entry()
        .branch(Update::filter_callback_query().endpoint(callback))
        .branch(Update::filter_message()
                .filter_map(|update: Update| update.chat().cloned())
                .branch(Message::filter_text().endpoint(text_message)));

    let db = init_db("reminder.db").unwrap();
    let commands = Commands::init();
    commands.set_commands(&bot).await;
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<Event>(100);

    {
        let bot = bot.clone();
        tokio::spawn(async move {
            let mut ctx = match ReminderCtx::new(bot, &mut cmd_rx, db) {
                Err(e) => panic!("Could not create reminder context: {e}"),
                Ok(ctx) => ctx,
            };
            if Ok(Ok(1)) != std::env::var("INITIAL_SCHEDULE_NOTIFY").map(|x| x.parse()) {
                checkout_schedule(&mut ctx).await;
            };
            loop {
                if let Err(e) = reminder_loop(&mut ctx).await {
                    eprintln!("Reminder loop returned error: {e}");
                }
            }
        });
    }

    Dispatcher::builder(bot, schema)
        .dependencies(dptree::deps![cmd_tx.clone(), commands])
        .enable_ctrlc_handler()
        .build()
        .dispatch()
        .await;
}
