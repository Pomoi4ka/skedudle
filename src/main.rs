use teloxide::{prelude::*, requests::*, types::{
    Chat, BotCommand, InlineKeyboardButton,
    InlineKeyboardMarkup, ParseMode, MessageId,
}, utils::html::*};
use std::collections::{BinaryHeap, HashMap, BTreeSet};
use tokio::time::{Duration, Instant, sleep, sleep_until};
use tokio::sync::mpsc::{self, Sender, Receiver};
use regex::Regex;
use std::str::FromStr;
use chrono::prelude::*;
use std::sync::Arc;
use std::fmt::Display;
use rusqlite::{Connection, params};
use tokio::sync::Mutex;
use scraper::{Html, Selector};

type Error = Box<dyn std::error::Error + Send + Sync>;

const RETRIES: u32 = 5;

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

        let local_time_constr = |y, m, d, h, min, sec| {
            let tm = Local.with_ymd_and_hms(y, m, d, h, min, sec);
            if chrono::LocalResult::<DateTime<chrono::Local>>::None == tm {
                Err("Could not construct time")
            } else {
                Ok(tm.unwrap())
            }
        };

        let dt = local_time_constr(year, month, day, self.hour, self.minute, second)?;
        let mut dt = (dt - Local::now()).num_seconds();
        if dt < 0 {
            if self.day.is_none() {
                dt += 3600*24;
            } else {
                dt = (local_time_constr(year + 1, month, day, self.hour, self.minute, second)?
                       - Local::now()).num_seconds();
            }
        }
        if dt < 0 {
            Err("Negative duration")
        } else {
            Ok(Duration::from_secs(dt.try_into().unwrap()))
        }
    }
}

impl FromStr for Time {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Define the regex pattern
        let re = Regex::new(r"^(?:(?:(\d{1,2})\.)?(\d{1,2})_)?(\d{1,2}):(\d{1,2})(?::(\d{1,2}))?$").unwrap();
        // Match the input string against the regex
        if let Some(caps) = re.captures(s) {
            let month = caps.get(1).map(|m| m.as_str().parse::<u32>().unwrap());
            let day = caps.get(2).map(|m| m.as_str().parse::<u32>().unwrap());
            let hour = caps[3].parse::<u32>().map_err(|_| "Invalid hour")?;
            let minute = caps[4].parse::<u32>().map_err(|_| "Invalid minute")?;
            let second = caps.get(5).map(|m| m.as_str().parse::<u32>().unwrap());

            Ok(Time { day, month, hour, minute, second })
        } else {
            Err("Invalid time format")
        }
    }
}

struct Fmt<T>(T);

fn timestamp_to_string(ts: i64) -> String {
    match Local.timestamp_opt(ts, 0) {
        chrono::LocalResult::None => "*died*".to_string(),
        time => time.unwrap().format("%Y-%m-%d %H:%M:%S").to_string(),
    }
}

impl Display for Fmt<Instant> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> Result<(), std::fmt::Error> {
        formatter.write_fmt(format_args!("{}", (Local::now() + (self.0 - Instant::now())).format("%Y-%m-%d %H:%M:%S")))?;
        Ok(())
    }
}

impl Display for Fmt<Duration> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> Result<(), std::fmt::Error> {
        let s = self.0.as_secs();
        let (w, d, h, m, s) = (
            s / (7*24*3600),
            (s / (24*3600)) % 7,
            (s / 3600) % 24,
            (s / 60) % 60,
            s % 60);
        let mut result = vec![];
        if w > 0 { result.push(format!("{w} wks")); }
        if d > 0 { result.push(format!("{d} dys")); }
        if h > 0 { result.push(format!("{h} hrs")); }
        if m > 0 { result.push(format!("{m} min")); }
        if s > 0 { result.push(format!("{s} secs")); }
        formatter.write_str(&result.join(" "))
    }
}

fn timestamp_to_instant(ts: i64) -> Instant {
    let s = ts - Local::now().timestamp();
    if s > 0 {
        Instant::now() + Duration::from_secs(s as u64)
    } else {
        Instant::now()
    }
}

fn instant_to_timestamp(i: Instant) -> i64 {
    Local::now().timestamp() + ((i - Instant::now()).as_secs() as i64)
}

const REMINDER_PAGE_SIZE: u64 = 8;

#[derive(Clone, Eq, PartialEq, Debug)]
struct Reminder {
    id: u64,
    chat: ChatId,
    message: String,
    firetime: Instant,
    period: Option<Duration>,
}

impl Reminder {
    fn new(
        chat: ChatId,
        message: String,
        firetime: Instant,
        period: Option<Duration>
    ) -> Self
    {
        Self {
            id: 0,
            chat,
            message,
            firetime,
            period
        }
    }

    async fn remind(&mut self, ctx: &mut ReminderCtx<'_>) {
        let dismiss_button = {
            let buttons: Vec<_> = vec![
                ["Dismiss"]
                    .iter()
                    .map(|&x| InlineKeyboardButton::callback(x.to_owned(), "dismiss_btn"))
                    .collect::<Vec<_>>()];

            InlineKeyboardMarkup::new(buttons)
        };
        let message = match self.message.as_str() {
            "" => &italic("*no message*"),
            _ => &self.message
        };
        let message = ctx.send_message_markdown_markup(
            self.chat, message, dismiss_button).await;
        let _ = if let Some(period) = self.period {
            self.firetime += period;
            ctx.reminders.push(self.clone());
            ctx.db.lock().await
                .execute("UPDATE Reminders SET firetime = ?2 WHERE id = ?1",
                         params![self.id, instant_to_timestamp(self.firetime)])
        } else {
            ctx.db.lock().await
                .execute("DELETE FROM Reminders WHERE id = ?1",
                         params![self.id])
        };

        match message {
            Ok(message) => {
                let _ = ctx.db.lock().await
                    .execute("INSERT INTO ActiveReminders VALUES (?1, ?2, ?3, ?4, ?5)",
                             params![message.id.0, self.chat.0, instant_to_timestamp(self.firetime),
                                     self.period.map(|x| x.as_secs()),
                                     match self.message.as_str() {
                                         "" => None,
                                         _ => Some(&self.message)
                                     }]);
            },
            Err(e) => eprintln!("Failed to send the message: {e}"),
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
struct Counter {
    name: String,
    description: String,
    count: i64,
}

enum KeyboardType {
    ActiveReminders,
    Reminders,
    Counters,
}

#[deny(dead_code)]
enum Event {
    Counters(ChatId),
    CreateCounter(ChatId, Counter),
    RemoveCounter(ChatId, Vec<String>, bool),
    RemoveReminder(u64),
    Remind(Reminder),
    Reminders(ChatId),
    ActiveReminders(ChatId),
    Inc(ChatId, String, bool),
    Dismiss(ChatId, MessageId),
    DismissAll(ChatId),
    ScheduleSubscribe(ChatId),
    ScheduleUnsubscribe(ChatId),
    Schedule(ChatId),
    UpdateKeyboard(KeyboardType, MessageId, ChatId, u64),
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
    chat: &'a Chat,
    tx: &'a Sender<Event>,
    args: &'a Vec<&'a str>,
    commands: &'a Commands<'a>
}

impl<'a> EventCtx<'a> {
    async fn send_message(&self, message: String) {
        let _ = ReminderCtx::wrap_retry(self.bot.send_message(self.chat.id, message)).await;
    }
}

fn parse_duration(duration: &str) -> Option<Duration> {
    let mut d = Duration::ZERO;
    let parts: Vec<_> = duration.split_inclusive(|x: char| !x.is_digit(10)).collect();
    if parts.is_empty() {
        return None
    }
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
    Some(d)
}

async fn add_reminder_dur(ctx: EventCtx<'_>, dur: Duration, period: Option<&str>) {
    let period_dur = if let Some(period) = period {
        if let Some(period) = parse_duration(&period) {
            Some(period)
        } else {
            ctx.send_message(format!("❌ Invalid duration format: {period}")).await;
            return;
        }
    } else {
        None
    };
    ctx.tx.send(Event::Remind(Reminder::new(
        ctx.chat.id,
        ctx.args[2 + 2*(period_dur.is_some() as usize)..].join(" "),
        Instant::now() + dur,
        period_dur
    ))).await.unwrap();
}

async fn add_reminder_at(ctx: EventCtx<'_>, time: &str, period: Option<&str>) {
    match Time::from_str(time) {
        Ok(time) => match time.to_duration_from_now() {
            Ok(dur) => add_reminder_dur(ctx, dur, period).await,
            Err(err) => ctx.send_message(format!("⚠ Failed to get duration: {err}")).await,
        },
        Err(e) => ctx.send_message(format!("❌ Invalid time format: {time}: {e}")).await,
    };
}

async fn add_reminder_after(ctx: EventCtx<'_>, duration: &str, period: Option<&str>) {
    if let Some(dur) = parse_duration(duration) {
        add_reminder_dur(ctx, dur, period).await;
    } else {
        ctx.send_message(format!("❌ Invalid duration format: {duration}")).await;
    }
}

async fn remind(ctx: EventCtx<'_>) {
    match ctx.args[..] {
        ["after", duration, "every", period, ..] => add_reminder_after(ctx, duration, Some(period)).await,
        ["after", duration, ..]                  => add_reminder_after(ctx, duration, None).await,
        ["at", time, "every", period, ..]        => add_reminder_at(ctx, time, Some(period)).await,
        ["at", time, ..]                         => add_reminder_at(ctx, time, None).await,
        [inv, ..] => ctx.send_message(format!("❌ Invalid syntax: {inv}")).await,
        [] => ctx.send_message("⚠ Event syntax: at <time> <message> | after <duration> <message>".to_string()).await,
    }
}

async fn new_counter(ctx: EventCtx<'_>) {
    match ctx.args[..] {
        [name] |
        [name, ..] =>
            ctx.tx.send(
                Event::CreateCounter(
                    ctx.chat.id,
                    Counter {
                        name: name.to_string(),
                        description: ctx.args[1..].join(" "),
                        count: 0
                    })
            ).await.unwrap(),
        [] => {
            let _ = ctx.send_message("⚠ Counter should have at least name".to_string()).await;
        },
    };
}

async fn list_counters(ctx: EventCtx<'_>) {
    ctx.tx.send(Event::Counters(ctx.chat.id)).await.unwrap();
}

async fn schedule_subscribe(ctx: EventCtx<'_>) {
    ctx.tx.send(Event::ScheduleSubscribe(ctx.chat.id)).await.unwrap();
}

async fn schedule_unsubscribe(ctx: EventCtx<'_>) {
    ctx.tx.send(Event::ScheduleUnsubscribe(ctx.chat.id)).await.unwrap();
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

async fn send_start(ctx: EventCtx<'_>) {
    let mut cmds = Vec::from_iter(&ctx.commands.commands);
    cmds.sort_by_key(|x| x.0);
    let _ = ReminderCtx::wrap_retry
        (ctx.bot.send_message
         (ctx.chat.id,
          cmds.iter().fold(String::new(), |mut s, command| {
              s.push_str(&format!("{}\n   - {}\n", command.0, command.1.1));
              s
          }))).await;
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

struct Commands<'a> {
    commands: HashMap<&'a str, (CommandEnums, &'a str)>,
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

async fn sleep_for_reminder(reminders: &BinaryHeap<Reminder>) {
    if let Some(reminder) = reminders.peek() {
        sleep_until(reminder.firetime).await;
    } else {
        sleep(Duration::MAX).await;
    }
}

struct ReminderCtx<'a> {
    bot: Bot,
    reminders: BinaryHeap<Reminder>,
    rx: &'a mut Receiver<Event>,
    db: Mutex<Connection>,
    schedule: BTreeSet<Schedule>,
}

impl<'a> ReminderCtx<'a> {
    fn new(bot: Bot, rx: &'a mut Receiver<Event>, db: Connection) -> Result<Self, Box<dyn std::error::Error>> {
        let reminders =
            BinaryHeap::from_iter(
                db.prepare("SELECT * FROM Reminders")?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?
                    .filter_map(|x| Some(x.ok()?))
                    .map(|(id, chat, firetime, period, message):
                         (_, _, _, Option<u64>, Option<String>)| Reminder {
                             id,
                             chat: ChatId(chat),
                             firetime: timestamp_to_instant(firetime),
                             period: period.map(Duration::from_secs),
                             message: message.unwrap_or("".to_string())
                         }));

        Ok(Self {
            bot,
            rx,
            db: db.into(),
            reminders,
            schedule: BTreeSet::new(),
        })
    }

    async fn update_keyboard
        (&self,
         kbt: KeyboardType,
         msg_id: MessageId,
         chat_id: ChatId,
         page: u64
        ) -> Result<(), Error>
    {
        match kbt {
            KeyboardType::ActiveReminders => {
                if self.get_active_reminders_count(chat_id).await? > 0 {
                    self.edit_message_reply_markup
                        (chat_id, msg_id, self.get_keyboard(chat_id, page, kbt).await)
                        .await?;
                    } else {
                        self.edit_message_text(chat_id, msg_id, "No active reminders").await?;
                }
            },
            KeyboardType::Counters => {
                if self.get_counter_count(chat_id).await? > 0 {
                    self.edit_message_reply_markup
                        (chat_id, msg_id, self.get_keyboard(chat_id, page, kbt).await)
                        .await?;
                } else {
                    self.edit_message_text(chat_id, msg_id, "No counters").await?;
                }
            },
            KeyboardType::Reminders => {
                if self.reminders.iter().filter(|x| x.chat == chat_id).count() > 0 {
                    self.edit_message_reply_markup
                        (chat_id, msg_id, self.get_keyboard(chat_id, page, kbt).await)
                        .await?;
                } else {
                    self.edit_message_text(chat_id, msg_id, "No reminders").await?;
                }
            },
        }
        Ok(())
    }

    async fn get_counter_count(&self, chat: ChatId) -> Result<u64, Error> {
        Ok(self.db.lock().await
            .query_row("SELECT COUNT(rowid) FROM Counters WHERE chat = ?1",
            params![chat.0], |x| x.get::<usize, u64>(0))?)
    }

    async fn get_active_reminders_count(&self, chat: ChatId) -> Result<u64, Error> {
        Ok(self.db.lock().await
            .query_row("SELECT COUNT(rowid) FROM ActiveReminders WHERE chat = ?1",
            params![chat.0], |x| x.get::<usize, u64>(0))?)
    }

    async fn get_active_reminders(&self, from_page: u64, chat: ChatId) -> Option<Vec<(String, i64, u64)>> {
        Some(self.db.lock().await
            .prepare("SELECT message, firetime, message_id FROM ActiveReminders WHERE chat = ?1 ORDER BY message_id ASC LIMIT ?2 OFFSET ?3").ok()?
            .query_map(params![chat.0, REMINDER_PAGE_SIZE, (from_page - 1) * REMINDER_PAGE_SIZE],
            |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?))).ok()?
            .filter_map(|x| Some(x.ok()?))
            .collect::<Vec<_>>())
    }

    async fn get_counters(&self, from_page: u64, chat: ChatId) -> Option<Vec<(String, u64)>> {
        Some(self.db.lock().await
            .prepare("SELECT name, count FROM Counters WHERE chat = ?1 ORDER BY name ASC LIMIT ?2 OFFSET ?3").ok()?
            .query_map(params![chat.0, REMINDER_PAGE_SIZE, (from_page - 1) * REMINDER_PAGE_SIZE],
            |x| Ok((x.get(0)?, x.get(1)?))).ok()?
            .filter_map(|x| Some(x.ok()?))
            .collect::<Vec<_>>())
    }

    async fn get_keyboard(&self, chat: ChatId, page: u64, kbt: KeyboardType) -> InlineKeyboardMarkup {
        let (total_pages, buttons, page_name) = match kbt {
            KeyboardType::ActiveReminders => {
                let total_pages = self.get_active_reminders_count(chat).await
                    .map(|x| (x + REMINDER_PAGE_SIZE - 1) / REMINDER_PAGE_SIZE).unwrap_or(0);
                if total_pages == 0 {
                    return InlineKeyboardMarkup::new(vec![vec![]]);
                }
                let page = std::cmp::min(total_pages, page);

                (total_pages,
                 self.get_active_reminders(page, chat).await.map(
                     |reminders| reminders.iter()
                     .map(|(desc, firetime, message_id)| InlineKeyboardButton::callback(
                             format!("{desc} | {}", timestamp_to_string(*firetime)),
                             format!("dismiss:{page}:{message_id}")))
                     .map(|x| vec![x]).collect()
                 ).unwrap_or(vec![]), "page_active")
            },
            KeyboardType::Reminders => {
                let total_pages = (self.reminders.iter().filter(|x| x.chat == chat).count()
                                   + REMINDER_PAGE_SIZE as usize - 1) as u64 / REMINDER_PAGE_SIZE;
                if total_pages == 0 {
                    return InlineKeyboardMarkup::new(vec![vec![]]);
                }
                let page = std::cmp::min(total_pages, page);

                (total_pages,
                 self.reminders.iter()
                 .filter(|x| x.chat == chat)
                 .skip(((page - 1) * REMINDER_PAGE_SIZE) as usize)
                 .take(REMINDER_PAGE_SIZE as usize)
                 .map(|x| InlineKeyboardButton::callback(
                     format!("{} | {}{}", x.message, Fmt(x.firetime),
                             x.period.map(|x| format!(" every {}", Fmt(x))).unwrap_or("".to_string())),
                     format!("remove:{page}:{}", x.id))
                 ).map(|x| vec![x]).collect(),
                 "page_reminders"
                )
            },
            KeyboardType::Counters => {
                let total_pages = self.get_counter_count(chat).await
                    .map(|x| (x + REMINDER_PAGE_SIZE - 1) / REMINDER_PAGE_SIZE).unwrap_or(0);
                if total_pages == 0 {
                    return InlineKeyboardMarkup::new(vec![vec![]]);
                }
                let page = std::cmp::min(total_pages, page);

                (total_pages,
                 self.get_counters(page, chat).await.map(
                     |counters| counters.iter()
                         .map(|(name, count)| [
                             (format!("{name}"), format!("counter_cntl:{name}")),
                             (format!("{count}"), format!("inc:{page}:{name}")),
                             ("❌".to_owned(), format!("remove_counter:{page}:{name}")),
                         ].iter()
                              .map(|(a, b)| InlineKeyboardButton::callback(a, b))
                              .collect())
                         .collect()
                 ).unwrap_or(vec![]), "page_counters")
            }
        };

        let placeholder = &"z".to_string();
        let controls = [
            if page > 1 {("←", &format!("{}:{}", page_name, page - 1))} else {("×", placeholder)},
            (&format!("{page} | {}", total_pages), placeholder),
            if page < total_pages {("→", &format!("{}:{}", page_name, page + 1))} else {("×", placeholder)}];
        let buttons: Vec<_> = buttons.iter()
            .map(|x| x.clone())
            .chain(vec![controls.iter()
                .map(|&x| InlineKeyboardButton::callback(x.0.to_owned(), x.1.to_owned()))
                .collect::<Vec<_>>()])
            .chain([("Close", "close")].iter()
                .map(|&x| InlineKeyboardButton::callback(x.0.to_owned(), x.1.to_owned()))
                .map(|x| vec![x])
                .collect::<Vec<_>>())
            .collect::<Vec<_>>();
        InlineKeyboardMarkup::new(buttons)
    }

    async fn dismiss_message(&self, chat_id: ChatId, message_id: MessageId) -> Result<(), Error> {
        self.edit_message_text_markdown(chat_id, message_id, &italic("*Dismissed*")).await?;
        self.db.lock().await.execute("DELETE FROM ActiveReminders WHERE message_id = ?1 AND chat = ?2",
                                    params![message_id.0, chat_id.0])?;
        Ok(())
    }

    async fn register_new_counter(&self, chat: ChatId, counter: Counter) -> Result<(), Error> {
        self.db.lock().await
            .execute("INSERT INTO Counters (chat, name, description) VALUES (?1, ?2, ?3)",
                     params![
                         chat.0,
                         counter.name.clone(),
                         match counter.description.as_str() {
                             "" => None,
                             desc => Some(desc),
                         }
                     ])?;
        Ok(())
    }

    async fn delete_counter(&self, chat: ChatId, name: &str) -> Result<(), Error> {
        self.db.lock().await
            .query_row("DELETE FROM Counters WHERE chat = ?1 AND name = ?2 RETURNING count",
                       params![chat.0, name], |row| row.get::<usize, u64>(0))?;
        Ok(())
    }

    async fn wrap_retry<R, P>(req: R) -> Result<Message, Error>
    where R: Request<Payload = P, Err = teloxide::RequestError> + Clone,
          P: Payload<Output = Message>
    {
        let mut attempt = 0;
        loop {
            match req.clone().send().await {
                Ok(message) => return Ok(message),
                Err(e) => {
                    attempt += 1;
                    if attempt >= RETRIES {
                        return Err(format!("Retries exceeded on message: {e}").into())
                    }
                }
            }
        }
    }

    async fn send_message(&self, id: ChatId, message: &str) -> Result<Message, Error> {
        Ok(Self::wrap_retry(self.bot.send_message(id, message)).await?)
    }

    async fn increment_counter(&self, chat: ChatId, name: &str) -> Result<i64, Error> {
        Ok(self.db.lock().await
            .query_row("UPDATE Counters SET count = count + 1 WHERE chat = ?1 AND name = ?2 RETURNING count",
                       params![chat.0, name], |row| row.get(0))?)
    }

    async fn send_message_markdown_markup(&self, id: ChatId, message: &str, keyboard: InlineKeyboardMarkup) -> Result<Message, Error>
    {
        Ok(Self::wrap_retry(self.bot.send_message(id, escape(message))
                            .reply_markup(keyboard)
                            .parse_mode(ParseMode::Html)).await?)
    }

    async fn edit_message_reply_markup(&self, chat: ChatId, msg_id: MessageId, ikb: InlineKeyboardMarkup) -> Result<Message, Error> {
        Ok(Self::wrap_retry(self.bot.edit_message_reply_markup(chat, msg_id).reply_markup(ikb)).await?)
    }

    async fn edit_message_text(&self, chat: ChatId, msg_id: MessageId, new_text: &str) -> Result<Message, Error> {
        Ok(Self::wrap_retry(self.bot.edit_message_text(chat, msg_id, new_text)).await?)
    }

    async fn edit_message_text_markdown(&self, chat: ChatId, msg_id: MessageId, new_text: &str) -> Result<Message, Error> {
        Ok(Self::wrap_retry(self.bot.edit_message_text(chat, msg_id, new_text).parse_mode(ParseMode::Html)).await?)
    }
}

async fn checkout_schedule(ctx: &mut ReminderCtx<'_>) -> Option<Vec<Schedule>> {
    let sched = format_schedule(&fetch_schedule().await.ok()?);
    let diff = sched.difference(&ctx.schedule).map(|x| x.clone()).collect();
    ctx.schedule = sched;
    Some(diff)
}

#[derive(Clone, Debug)]
struct Schedule(usize, String);

impl Eq for Schedule {}

impl PartialEq for Schedule {
    fn eq(&self, other: &Self) -> bool {
        self.1.eq(&other.1)
    }
}

impl Ord for Schedule {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.partial_cmp(other).unwrap()
    }
}

impl PartialOrd for Schedule {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        if self.1.eq(&other.1) { Some(std::cmp::Ordering::Equal) }
        else { Some(self.0.cmp(&other.0) )}
    }
}

fn format_schedule(sched: &Vec<Vec<String>>) -> BTreeSet<Schedule> {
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
    .enumerate()
    .map(|(a, b)| Schedule(a, b))
    .collect()
}

async fn remind_subscribers(sched: &Vec<Schedule>, ctx: &ReminderCtx<'_>) -> Result<(), Error> {
    let chats = ctx.db.lock().await
        .prepare("SELECT chat FROM Subscribers")?
        .query_map([], |row| row.get::<usize, i64>(0))?
        .filter_map(|x| x.ok())
        .collect::<Vec<_>>();
    for chat in chats {
        for s in sched.iter() {
            ctx.send_message(ChatId(chat), &s.1).await?;
        }
    }
    Ok(())
}

async fn reminder_loop(ctx: &mut ReminderCtx<'_>) -> Result<(), Error> {
    tokio::select! {
        _ = sleep(Duration::from_secs(10*60)) => {
            if let Some(sched) = checkout_schedule(ctx).await {
                remind_subscribers(&sched, &ctx).await?;
            }
        },
        _ = sleep_for_reminder(&ctx.reminders) => {
            if let Some(mut reminder) = ctx.reminders.pop() {
                reminder.remind(ctx).await;
            }
        },
        Some(resp) = ctx.rx.recv() => {
            match resp {
                Event::RemoveReminder(id) => {
                    ctx.reminders.retain(|x| x.id != id);
                    ctx.db.lock().await
                        .execute("DELETE FROM Reminders WHERE id = ?1", params![id])?;
                },
                Event::Reminders(chat) => {
                    let answer = if ctx.reminders.iter().filter(|x| x.chat == chat).count() > 0 {
                        "📄 Reminders:\n"
                    } else {
                        "No reminders is set"
                    };
                    ctx.send_message_markdown_markup(chat, answer, ctx.get_keyboard(chat, 1, KeyboardType::Reminders).await).await?;
                },
                Event::Inc(chat, name, log) => {
                    let val = ctx.increment_counter(chat, &name).await;
                    if log {
                        ctx.send_message(chat, &match val {
                            Ok(count) => format!("{}", count),
                            Err(_) => format!("❌ No such counter {name}"),
                        }).await?;
                    }
                },
                Event::CreateCounter(chatid, counter) => {
                    match ctx.register_new_counter(chatid, counter).await {
                        Ok(_) => ctx.send_message(chatid, "✅ Counter added."),
                        Err(_) => ctx.send_message(chatid, "❌ Such counter already exists."),
                    }.await?;
                },
                Event::Remind(mut reminder) => {
                    ctx.send_message(reminder.chat, "✅ Reminder added.").await?;
                    ctx.db.lock().await
                        .query_row("INSERT INTO Reminders (chat, firetime, period, message) VALUES (?1, ?2, ?3, ?4) RETURNING id",
                                   params![reminder.chat.0, instant_to_timestamp(reminder.firetime),
                                           reminder.period.map(|x| x.as_secs()),
                                           match reminder.message.as_str() {
                                               "" => None,
                                               _ => Some(reminder.message.as_str()),
                                           }], |row| row.get(0)).map(|x: u64| reminder.id = x)?;
                    ctx.reminders.push(reminder);
                },
                Event::Counters(chat) => {
                    ctx.send_message_markdown_markup(chat, "📄 Counters:\n", ctx.get_keyboard(chat, 1, KeyboardType::Counters).await).await?;
                },
                Event::ActiveReminders(chat) => {
                    let mut answer = String::new();

                    answer.push_str(if ctx.get_active_reminders_count(chat).await? > 0 {
                        "📄 Active reminders:\n"
                    } else {
                        "No active reminders"
                    });
                    ctx.send_message_markdown_markup(chat, &answer, ctx.get_keyboard(chat, 1, KeyboardType::ActiveReminders).await).await?;
                },
                Event::RemoveCounter(chat, names, log) => {
                    let mut failed = vec![];
                    for name in names {
                        if ctx.delete_counter(chat, &name).await.is_err() {
                            failed.push(name);
                        }
                    }
                    if log {
                        ctx.send_message(chat, &match failed[..] {
                            [] => "✅ Counters removed.".to_string(),
                            [..] => format!("❌ Counters `{}` weren't found.", failed.join(", ")),
                        }).await?;
                    }
                },
                Event::Dismiss(chat, message_id) => {
                    ctx.dismiss_message(chat, message_id).await?;
                },
                Event::ScheduleSubscribe(chat) => {
                    let msg = match ctx.db.lock().await
                        .query_row("INSERT OR IGNORE INTO Subscribers VALUES (?1) RETURNING chat",
                                   params![chat.0], |row| row.get::<usize, u64>(0)) {
                            Ok(_) => "Subscribed",
                            Err(_) => "Already subscribed",
                        };
                     ctx.send_message(chat, msg).await?;
                },
                Event::ScheduleUnsubscribe(chat) => {
                    let msg = match ctx.db.lock().await
                        .query_row("DELETE FROM Subscribers WHERE chat = ?1 RETURNING chat",
                                   params![chat.0], |row| row.get::<usize, u64>(0)) {
                            Ok(_) => "Unsubscribed",
                            Err(_) => "Not subscribed",
                        };
                     ctx.send_message(chat, msg).await?;
                },
                Event::Schedule(chat) => {
                    for s in format_schedule(&fetch_schedule().await?) {
                        ctx.send_message(chat, &s.1).await?;
                    }
                },
                Event::DismissAll(chat) => {
                    let active: Vec<(i64, i32)> = ctx.db.lock().await
                        .prepare("SELECT chat, message_id FROM ActiveReminders WHERE chat = ?1")?
                        .query_map(params![chat.0], |row| Ok((row.get(0)?, row.get(1)?)))?
                        .filter_map(|x| x.ok())
                        .collect();
                    for &(chat, message) in &active {
                        ctx.dismiss_message(ChatId(chat), MessageId(message)).await?;
                    }
                    ctx.send_message(chat, &format!("{} active reminders dismissed", active.len())).await?;
                },
                Event::UpdateKeyboard(kbt, msg_id, chat_id, updt) => {
                    ctx.update_keyboard(kbt, msg_id, chat_id, updt).await?;
                },
            }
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
    let mut table = vec![];
    let mut spans = HashMap::new();
    for (y, row) in table_elem.select(&Selector::parse("tr").unwrap()).enumerate() {
        let mut x = 0;
        let mut cols = vec![];
        for col in row.select(&Selector::parse("td").unwrap()) {
            let text = col.text().map(|x| x.to_string()).collect::<Vec<_>>().join("");
            let colspan = col.attr("colspan").map(|x| x.parse::<usize>().unwrap_or(1)).unwrap_or(1);
            if let Some(Some(rowspan)) = col.attr("rowspan").map(|x| x.parse::<usize>().ok()) {
                (y+1..rowspan+y).for_each(|y| {
                    spans.insert((y, x), (colspan, text.clone()));
                });
            }

            (0..colspan).for_each(|_| cols.push(text.clone()));
            x += colspan;
            if let Some((colspan, text)) = spans.remove(&(y, x)) {
                (0..colspan).for_each(|_| cols.push(text.clone()));
                x += colspan;
            }
        }
        if cols.iter().any(|col| !col.is_empty()) {
            table.push(cols);
        }
    }

    Ok(table)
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
