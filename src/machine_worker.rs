use crate::*;
use std::pin::Pin;
use std::sync::Arc;
use vm::types::Primitive;
use futures::{Future, FutureExt, future::{self, TryMaybeDone, try_maybe_done}};

// TODO: make machines restore their state

pub enum Request {
    SendMessage(ChatId, String),
    ReportError(vm::RuntimeError)
}

type ExternResult = Pin<Box<dyn Future<Output = Result<(), vm::RuntimeError>> + Send>>;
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
}

impl MachineWorker {
    const MACHINE_INSTRUCTION_LIMIT: usize = 250000;
    const PROCESS_INSTRUCTION_LIMIT: usize = 100000;

    pub fn new(sched: Sender<Request>) -> Self {

        async fn foo(sched: Sender<Request>, chat: ChatId, p: Process, _: Vec<Primitive>)
                     -> Result<(), vm::RuntimeError>
        {
            sched.send(Request::SendMessage(chat, "Hello from foo!".to_owned())).await.unwrap();
            let mut p = p.lock().await;
            p.push(Primitive::Null)?;
            p.state = vm::ProcessState::Ready;
            Ok(())
        }
        Self {
            sched,
            externs: HashMap::from([
                ("foo", CallableExtern::new(|a, b, c, d| foo(a, b, c, d).boxed()))
            ]),
            waiting: Vec::new(),
        }
    }

    async fn execute_proc(&mut self, chat: ChatId, pc: &mut usize, process_ref: Process) -> Result<bool, vm::RuntimeError> {
        use vm::ProcessState::*;

        let mut process = process_ref.lock().await;

        let pil = std::cmp::min(Self::MACHINE_INSTRUCTION_LIMIT - *pc, Self::PROCESS_INSTRUCTION_LIMIT);
        match process.state {
            Ready => process.emul(pc, pil)?,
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
            Halted => return Ok(true),
            Waiting => {},
            Running => {}
        }
        Ok(false)
    }

    async fn execute_machine(&mut self, chat: ChatId, machine: &mut vm::Machine) -> bool {
        if machine.procs.len() == 0 {
            return true
        }
        let ipc = machine.pc;
        loop {
            let pid = machine.pid % machine.procs.len();
            let proc = machine.procs[pid].clone();
            match self.execute_proc(chat, &mut machine.pc, proc).await {
                Err(err) => {
                    self.sched.send(Request::ReportError(err)).await.expect("Channel should not be closed");
                    machine.procs.swap_remove(pid);
                },
                Ok(false) => {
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
            if ms.machines.len() == self.waiting.len() {
                tokio::select! {
                    _ = Self::program_receiver(&mut ms, &mut rx) => {}
                    (err, _, _) = future::select_all(&mut self.waiting) => {
                        if let Err(err) = err {
                            self.sched.send(Request::ReportError(err)).await.expect("Channel should not be closed");
                        }
                    }
                }
            } else {
                if ms.machines.is_empty() || !rx.is_empty() {
                    Self::program_receiver(&mut ms, &mut rx).await;
                }
                self.execute_machines(&mut ms).await;
                for waiting in &mut self.waiting {
                    if let Err(err) = try_maybe_done(waiting).await {
                        self.sched.send(Request::ReportError(err)).await.expect("Channel should not be closed");
                    }
                }
            }
        }
    }
}
