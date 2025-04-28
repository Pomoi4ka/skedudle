use teloxide::{prelude::*, requests::*, types::{
    Chat, BotCommand, InlineKeyboardButton,
    InlineKeyboardMarkup, ParseMode, MessageId,
    MessageEntityKind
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
mod vm;

mod machine_worker;
use machine_worker::*;

use vm::compiler;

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
    Start,
    Run,
    Program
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
                ("/run",                 (CommandEnums::Run,                  "Compile and run program")),
                ("/program",             (CommandEnums::Program,              "Compile and save the program")),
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

async fn checkout_schedule(ctx: &mut Scheduler) -> Option<Vec<String>> {
    let sched = format_schedule(&fetch_schedule().await.ok()?);
    let diff = sched.iter()
        .filter(|x| ctx.schedule.iter().all(|y| &y != x))
        .cloned()
        .collect::<Vec<_>>();
    ctx.schedule = sched;
    Some(diff)
}

async fn callback(bot: Bot, q: CallbackQuery, tx: Sender<Event>) -> Result<(), Error> {
    if let Some(ref data) = q.data {
        bot.answer_callback_query(q.id).await?;
        if let Some(message) = q.message {
            tx.send(Event::Callback(message.chat().id, message.id(), data.parse::<u64>()?)).await?;
        }
    }
    Ok(())
}

impl CommandEnums {
    async fn run(&self, ctx: EventCtx<'_>) -> Result<(), Error> {
        let externs = HashMap::from([
            ("sleep", 2),
            ("send_message", 3)
        ]);

        Ok(match self {
            Self::Start               => send_start(ctx).await,
            Self::Reminders           => ctx.tx.send(Event::Reminders(ctx.chat.id)).await?,
            Self::Remind              => remind(ctx).await,
            Self::NewCounter          => new_counter(ctx).await,
            Self::Counters            => list_counters(ctx).await,
            Self::ActiveReminders     => ctx.tx.send(Event::ActiveReminders(ctx.chat.id)).await?,
            Self::RemoveCounter       => ctx.tx.send(
                Event::RemoveCounter(ctx.chat.id, ctx.args.iter()
                                     .map(|x| x.to_string()).collect(),
                                     true)).await?,
            Self::ScheduleSubscribe   => schedule_subscribe(ctx).await,
            Self::ScheduleUnsubscribe => schedule_unsubscribe(ctx).await,
            Self::Schedule            => ctx.tx.send(Event::Schedule(ctx.chat.id)).await?,
            Self::DismissAll          => ctx.tx.send(Event::DismissAll(ctx.chat.id)).await?,
            Self::Program             => {
                if let Some(ref program) = ctx.program {
                    match compiler::compile(&program, externs) {
                        Ok(program) => ctx.tx.send(Event::AddUserProgram(ctx.chat.id, ctx.message.id, program)).await?,
                        Err(err) => ctx.send_message(format!("{err}")).await,
                    }
                } else {
                    ctx.send_message("No program is provided").await;
                }
            },
            Self::Run                 => {
                if let Some(ref program) = ctx.program {
                    match compiler::compile(&program, externs) {
                        Ok(program) => ctx.tx.send(Event::RunUserProgram(ctx.chat.id, program)).await?,
                        Err(err) => ctx.send_message(format!("{err}")).await
                    }
                } else {
                    ctx.send_message("No program is provided").await;
                }
            },
        })
    }
}

async fn text_message(bot: Bot, chat: Chat, commands: Arc<Commands<'_>>, tx: Sender<Event>, message: Message, message_text: String) -> Result<(), Error> {
    let command = message_text.split_once("\n").map(|x| x.0).unwrap_or(&message_text);
    let mut parts = command.split(' ').filter(|x| !x.is_empty());
    let command = parts.next().ok_or("Empty command")?;
    let args: Vec<_> = parts.collect();
    let program = message.parse_entities()
        .map(|es| es.iter()
             .filter(|e| match e.kind() {
                 &MessageEntityKind::Pre{..} => true,
                 _ => false,
             })
             .map(|e| e.text())
             .next())
        .flatten()
        .map(|x| x.to_owned());

    let command_ctx = EventCtx {
        bot,
        chat: &chat,
        tx: &tx,
        args,
        commands: &commands,
        program,
        message
    };
    match command.chars().next() {
        Some('/') => {
            if let Some(command) = commands.commands.get(command.split("@").next().unwrap()) {
                command.0.run(command_ctx).await?;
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
        None => {}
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

async fn remind_subscribers(sched: &Vec<String>, ctx: &Scheduler) -> Result<(), Error> {
    let chats = ctx.db.lock().await
        .prepare("SELECT chat FROM Subscribers")?
        .query_map([], |row| row.get::<usize, i64>(0))?
        .filter_map(|x| x.ok())
        .collect::<Vec<_>>();
    for chat in chats {
        for s in sched {
            // Ignore errors in case when user blocked the bot
            let _ = ctx.send_message(ChatId(chat), s).await;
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
    c.execute_batch("
CREATE TABLE IF NOT EXISTS Reminders (
id INTEGER PRIMARY KEY ASC AUTOINCREMENT,
chat INTEGER NOT NULL,
firetime INTEGER NOT NULL,
period INTEGER,
message TEXT);

CREATE TABLE IF NOT EXISTS ActiveReminders (
message_id INTEGER NOT NULL,
chat INTEGER NOT NULL,
firetime INTEGER NOT NULL,
period INTEGER,
message TEXT,
PRIMARY KEY (message_id, chat));

CREATE TABLE IF NOT EXISTS Counters (
chat INTEGER NOT NULL,
name TEXT NOT NULL,
count INTEGER NOT NULL DEFAULT 0,
description TEXT DEFAULT NULL,
PRIMARY KEY (chat, name));

CREATE TABLE IF NOT EXISTS Subscribers (
chat INTEGER NOT NULL PRIMARY KEY);

CREATE TABLE IF NOT EXISTS MessageButtons (
chat INTEGER NOT NULL,
message_id INTEGER NOT NULL,
deleted_at DATETIME DEFAULT NULL,
handler_id INTEGER NOT NULL);

CREATE TABLE IF NOT EXISTS ButtonHandlers (
id INTEGER PRIMARY KEY ASC AUTOINCREMENT,
handle TEXT NOT NULL);

CREATE TRIGGER IF NOT EXISTS delete_deleted_buttons
AFTER INSERT ON MessageButtons
FOR EACH ROW
BEGIN
    DELETE FROM ButtonHandlers WHERE id IN (
        SELECT handler_id FROM MessageButtons WHERE deleted_at <= datetime('now', '-1 minute')
    );
    DELETE FROM MessageButtons WHERE deleted_at <= datetime('now', '-1 minute');
END;

CREATE TABLE IF NOT EXISTS Programs (
    chat INTEGER NOT NULL,
    message_id INTEGER NOT NULL,
    bytecode BLOB,
    PRIMARY KEY (chat, message_id));
")?;
    Ok(c)
}

#[tokio::main]
async fn main() {
    let bot = Bot::from_env();
    let schema = dptree::entry()
        .branch(Update::filter_callback_query().endpoint(callback))
        .branch(Update::filter_message()
                .filter_map(|update: Update| update.chat().cloned())
                .branch(Message::filter_text().endpoint(text_message)))
        .branch(Update::filter_edited_message()
                .filter_map(|update: Update| update.chat().cloned())
                .branch(Message::filter_text().endpoint(text_message)));

    let db = init_db("reminder.db").unwrap();
    let commands = Commands::init();
    commands.set_commands(&bot).await;
    let (cmd_tx, cmd_rx) = mpsc::channel::<Event>(100);

    {
        let bot = bot.clone();
        tokio::spawn(async move {
            let mut ctx = match Scheduler::new(bot, cmd_rx, db) {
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
