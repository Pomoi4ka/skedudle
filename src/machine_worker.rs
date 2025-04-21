use crate::*;
use std::pin::Pin;
use std::sync::Arc;
use vm::types::Primitive;
use futures::{Future, FutureExt, future};
use tokio::sync::MutexGuard;
use futures::poll;
use futures::task::Poll::{Ready, Pending};
use std::collections::HashSet;

// TODO: make machines restore their state

pub enum Request {
    SendMessage(ChatId, String),
    ReportError(ChatId, String)
}

type ExternResult = Pin<Box<dyn Future<Output = Result<(), (ChatId, String)>> + Send>>;
type ExternFn = Arc<dyn Extern + Send + Sync>;

trait Extern {
    fn call(&self,
            sched: Sender<Request>,
            chat: ChatId,
            process: Process,
            args: Vec<Primitive>) -> ExternResult;
}

impl<F: Fn(Sender<Request>, ChatId, Process, Vec<Primitive>) -> ExternResult>
Extern for CallableExtern<F>
{
    fn call(&self,
            sched: Sender<Request>,
            chat: ChatId,
            process: Process,
            args: Vec<Primitive>) -> ExternResult {
        Box::pin((self.f)(sched, chat, process, args))
    }
}

struct CallableExtern<F: Fn(Sender<Request>, ChatId, Process, Vec<Primitive>) -> ExternResult>
{
    f: F
}

impl<F: Fn(Sender<Request>, ChatId, Process, Vec<Primitive>) -> ExternResult + Send + Sync + 'static>
    CallableExtern<F>
{
    fn new(f: F) -> ExternFn {
        Arc::new(Self {f})
    }
}

type Machine = Arc<Mutex<vm::Machine>>;
type Process = Arc<Mutex<vm::Process>>;

struct Machines {
    machines: HashMap<ChatId, Machine>,
    mvec: Vec<(ChatId, Machine)>,
    mid: usize,
}

impl Machines {
    fn new() -> Self {
        Self {
            machines: HashMap::new(),
            mvec: vec![],
            mid: 0
        }
    }

    fn add_machine(&mut self, chat: ChatId, m: vm::Machine) {
        let m = Arc::new(Mutex::new(m));
        self.machines.insert(chat, m.clone());
        self.mvec.push((chat, m));
    }
}

pub struct MachineWorker {
    externs: HashMap<&'static str, ExternFn>,
    sched: Sender<Request>,
    waiting: Vec<ExternResult>,
    procs: usize,
}

struct SwitchCtx<'a> {
    chat: ChatId,
    proc: MutexGuard<'a, vm::Process>,
}

impl Drop for SwitchCtx<'_> {
    fn drop(&mut self) {
        use vm::ProcessState::*;
        self.proc.state = match &self.proc.state {
            Waiting => Ready,
            Halted => Halted,
            other => *other
        }
    }
}

impl<'a> SwitchCtx<'a> {
    async fn new(chat: ChatId, proc: &'a Process) -> Self {
        let proc = proc.lock().await;
        Self {chat, proc}
    }

    fn error(&mut self, err: vm::RuntimeError) -> Result<(), (ChatId, String)> {
        self.proc.state = vm::ProcessState::Halted;
        Err((self.chat, format!("{err}\nStacktrace:\n{}", self.proc.stack_trace())))
    }

    fn push(&mut self, p: Primitive) -> Result<(), (ChatId, String)> {
        match self.proc.push(p) {
            Ok(()) => Ok(()),
            Err(err) => self.error(err)
        }
    }

    fn _primitive_to_string_helper(&self, p: Primitive, vl: &mut HashSet<u32>) -> String {
        use Primitive::*;
        match p {
            Integer(i) => format!("{i}"),
            Float(i) => format!("{i}"),
            String(n) => self.get_string(n).to_owned(),
            Size(s) => format!("<function$0x{s:0<4x}>"),
            List(i) => {
                if vl.contains(&i) {
                    return "[...]".to_owned()
                }
                let mut result = "[".to_string();

                if let Some(list) = self.proc.lists.get(&i) {
                    vl.insert(i);
                    list.iter().enumerate().for_each(|(i, &p)| {
                        if i > 0 {result += ", "}
                        result += &self._primitive_to_string_helper(p, vl);
                    });
                    vl.remove(&i);
                }
                result += "]";
                result
            }
            _ => "".to_owned()
        }
    }

    fn primitive_to_string(&self, p: Primitive) -> String {
        let mut visited_lists = HashSet::new();
        self._primitive_to_string_helper(p, &mut visited_lists)
    }

    fn get_string(&self, id: u32) -> &String {
        &self.proc.program.strings[id as usize]
    }
}

impl MachineWorker {
    const MACHINE_INSTRUCTION_LIMIT: usize = 250000;
    const PROCESS_INSTRUCTION_LIMIT: usize = 100000;

    pub fn new(sched: Sender<Request>) -> Self {
        async fn send_message(sched: Sender<Request>, chat: ChatId, p: Process, mut args: Vec<Primitive>)
                    -> Result<(), (ChatId, String)>
        {
            let mut p = SwitchCtx::new(chat, &p).await;

            if args.is_empty() {
                p.error(vm::RuntimeError::WrongArgumentCount)?;
            }

            let mut buffer = String::new();
            while let Some(arg) = args.pop() {
                buffer += &p.primitive_to_string(arg);
            }
            sched.send(Request::SendMessage(chat, buffer.clone())).await.unwrap();
            p.push(Primitive::Null)?;
            Ok(())
        }

        async fn sleep(sched: Sender<Request>, chat: ChatId, p: Process, mut args: Vec<Primitive>)
                     -> Result<(), (ChatId, String)>
        {
            let mut p = SwitchCtx::new(chat, &p).await;

            if args.is_empty() {
                p.error(vm::RuntimeError::WrongArgumentCount)?;
            }

            match args.pop() {
                Some(Primitive::Integer(n)) => {
                    tokio::time::sleep(Duration::new(n as u64, 0)).await;
                },
                _ => {}
            }
            p.push(Primitive::Null)?;
            Ok(())
        }

        Self {
            procs: 0,
            sched,
            externs: HashMap::from([
                ("sleep", CallableExtern::new(|a, b, c, d| sleep(a, b, c, d).boxed())),
                ("send_message", CallableExtern::new(|a, b, c, d| send_message(a, b, c, d).boxed()))
            ]),
            waiting: Vec::new(),
        }
    }

    async fn execute_proc(&mut self, chat: ChatId, pc: &mut usize, process_ref: Process) -> Result<bool, vm::RuntimeError> {
        use vm::ProcessState::*;

        let mut process = match process_ref.try_lock() {
            Ok(process) => process,
            Err(_) => return Ok(false)
        };

        let pil = std::cmp::min(Self::MACHINE_INSTRUCTION_LIMIT - *pc, Self::PROCESS_INSTRUCTION_LIMIT);
        match process.state {
            Ready => {
                process.state = Running;
                process.emul(pc, pil)?;
            },
            Switching => {
                if let Some((name, arity)) = process.get_interrupt() {
                    if let Some(ext) = self.externs.get(name) {
                        process.state = Waiting;
                        let args = process.get_args(arity);
                        self.waiting.push(ext.call(self.sched.clone(), chat, process_ref.clone(), args));
                    } else {
                        return Err(vm::RuntimeError::LinkageFailure(name.to_owned()))
                    }
                }
            },
            Halted => {
                self.procs -= 1;
                return Ok(true)
            },
            Waiting => {},
            Running => {}
        }
        Ok(false)
    }

    async fn execute_machine(&mut self, chat: ChatId, machine: &mut vm::Machine) -> bool {
        let ipc = machine.pc;
        let limit = std::cmp::min(6, machine.procs.len());
        for _ in 0..limit {
            let pid = machine.pid % match machine.procs.len() {
                0 => return true,
                n => n
            };
            let proc = machine.procs[pid].clone();
            match self.execute_proc(chat, &mut machine.pc, proc.clone()).await {
                Err(err) => {
                    let err = format!("{err}\nStacktrace:\n{}",
                                      proc.lock().await.stack_trace());
                    self.sched.send(Request::ReportError(chat, err)).await
                        .expect("Channel should not be closed");
                    machine.procs.swap_remove(pid);
                },
                Ok(true) => {
                    machine.procs.swap_remove(pid);
                }
                _ => {
                    machine.pid = pid + 1;
                },
            }
            if machine.pc.wrapping_sub(ipc) >= Self::MACHINE_INSTRUCTION_LIMIT {
                break
            }
        }
        machine.procs.len() == 0
    }

    async fn execute_machines(&mut self, ms: &mut Machines) -> bool {
        if ms.machines.len() == 0 {
            return true
        }

        let limit = std::cmp::min(6, ms.machines.len());
        for _ in 0..limit {
            let mid = ms.mid % ms.machines.len();
            let (chat, machine) = &mut ms.mvec[mid];
            if self.execute_machine(*chat, &mut *machine.lock().await).await {
                ms.machines.remove(&chat);
                ms.mvec.swap_remove(mid);
            } else {
                ms.mid = mid + 1;
            }
        }
        ms.machines.len() == 0
    }

    async fn program_receiver(ms: &mut Machines, rx: &mut Receiver<(ChatId, compiler::Program)>) {
        if let Some((chat, program)) = rx.recv().await {
            if !ms.machines.contains_key(&chat) {
                ms.add_machine(chat, vm::Machine::new());
            }
            if let Some(machine) = ms.machines.get_mut(&chat) {
                (*machine.lock().await).create_process(program);
            }
        }
    }

    pub async fn schedule(&mut self, mut rx: Receiver<(ChatId, compiler::Program)>) {
        let mut ms = Machines::new();
        loop {
            if !self.waiting.is_empty() && self.procs == self.waiting.len() {
                tokio::select! {
                    _ = Self::program_receiver(&mut ms, &mut rx) => {
                        self.procs += 1;
                    }
                    (err, i, _) = future::select_all(&mut self.waiting) => {
                        if let Err((chat, err)) = err {
                            self.sched.send(Request::ReportError(chat, err)).await.expect("Channel should not be closed");
                        }
                        let _ = self.waiting.swap_remove(i);
                    }
                }
            } else {
                if ms.machines.is_empty() || !rx.is_empty() {
                    Self::program_receiver(&mut ms, &mut rx).await;
                    self.procs += 1;
                }
                self.execute_machines(&mut ms).await;
                let mut ready = vec![];
                for (i, waiting) in self.waiting
                    .iter_mut()
                    .enumerate()
                    .rev()
                {
                    match poll!(waiting) {
                        Ready(Ok(_)) => {
                            ready.push(i);
                        }
                        Ready(Err((chat, err))) => {
                            self.sched.send(Request::ReportError(chat, err)).await.expect("Channel should not be closed");
                            ready.push(i);
                        },
                        Pending => {}
                    }
                }
                ready.iter().for_each(|&i| { let _ = self.waiting.swap_remove(i); });
            }
        }
    }
}
