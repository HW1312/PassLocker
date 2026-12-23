use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    sync::Arc,
    thread,
    time::Duration,
};

use vault_core::Secret;
use windows::{
    Win32::{
        Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{
            FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_DUPLEX,
            SECURITY_IDENTIFICATION,
        },
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId,
            GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
        },
    },
    core::{PCWSTR, w},
};

use crate::platform::{Program, wide};

const LONGEST_MESSAGE: u32 = 256 * 1024;
const BUFFER: u32 = 4096;
const ATTEMPTS: u32 = 20;
const BETWEEN_ATTEMPTS: Duration = Duration::from_millis(25);

pub fn read_message(from: &mut impl Read) -> io::Result<Secret> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length > LONGEST_MESSAGE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut message = vec![0; length as usize];
    from.read_exact(&mut message)?;
    String::from_utf8(message)
        .map(Secret::new)
        .map_err(|_| io::ErrorKind::InvalidData.into())
}

pub fn write_message(to: &mut impl Write, message: &Secret) -> io::Result<()> {
    let message = message.expose().as_bytes();
    let length = u32::try_from(message.len()).map_err(|_| io::ErrorKind::InvalidData)?;
    to.write_all(&length.to_le_bytes())?;
    to.write_all(message)?;
    to.flush()
}

fn create(name: &[u16], first: bool) -> windows::core::Result<File> {
    let flags = if first {
        FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        FILE_FLAGS_AND_ATTRIBUTES(0)
    };
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `descriptor` is freed exactly once after use, and `File` takes over the handle.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;GA;;;OW)"),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let pipe = CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            PIPE_ACCESS_DUPLEX | flags,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER,
            BUFFER,
            0,
            Some(&security),
        );
        let error = windows::core::Error::from_thread();
        LocalFree(Some(HLOCAL(descriptor.0)));
        if pipe.is_invalid() {
            return Err(error);
        }
        Ok(File::from_raw_handle(pipe.0))
    }
}

fn wait_for_caller(pipe: &File) -> bool {
    // SAFETY: The handle belongs to `pipe`, which is still open.
    match unsafe { ConnectNamedPipe(HANDLE(pipe.as_raw_handle()), None) } {
        Ok(()) => true,
        Err(error) => error.code() == ERROR_PIPE_CONNECTED.to_hresult(),
    }
}

fn caller(pipe: &File) -> Option<Program> {
    let mut id = 0;
    // SAFETY: The handle belongs to `pipe`, which is still open.
    unsafe { GetNamedPipeClientProcessId(HANDLE(pipe.as_raw_handle()), &mut id) }.ok()?;
    Program::of(id)
}

fn is_this_program(other: &Program) -> bool {
    Program::current().is_some_and(|own| own.path == other.path)
}

pub fn serve(
    name: &str,
    answer: impl Fn(&Program, Secret) -> Option<Secret> + Send + Sync + 'static,
) -> windows::core::Result<()> {
    let name = wide(name);
    let mut pipe = create(&name, true)?;
    let answer = Arc::new(answer);
    thread::spawn(move || {
        loop {
            let connected = wait_for_caller(&pipe);
            let Ok(next) = create(&name, false) else {
                return;
            };
            let mut current = std::mem::replace(&mut pipe, next);
            if !connected {
                thread::sleep(BETWEEN_ATTEMPTS);
                continue;
            }
            let answer = answer.clone();
            thread::spawn(move || {
                let Some(caller) = caller(&current).filter(is_this_program) else {
                    return;
                };
                if let Ok(message) = read_message(&mut current)
                    && let Some(reply) = answer(&caller, message)
                    && write_message(&mut current, &reply).is_ok()
                {
                    let _ = current.read(&mut [0]);
                }
            });
        }
    });
    Ok(())
}

pub fn ask(name: &str, message: &Secret) -> io::Result<Secret> {
    let mut attempt = 0;
    let mut pipe = loop {
        let opened = OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(name);
        match opened {
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) && attempt < ATTEMPTS =>
            {
                attempt += 1;
                thread::sleep(BETWEEN_ATTEMPTS);
            }
            opened => break opened?,
        }
    };
    let mut id = 0;
    // SAFETY: The handle belongs to `pipe`, which is still open.
    unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut id) }?;
    if !Program::of(id).is_some_and(|server| is_this_program(&server)) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    write_message(&mut pipe, message)?;
    read_message(&mut pipe)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(test: &str) -> String {
        format!(r"\\.\pipe\PassLocker-test-{}-{test}", std::process::id())
    }

    #[test]
    fn several_questions_get_their_own_answers() {
        let name = name("answers");
        serve(&name, |caller, message| {
            assert_eq!(caller.id, std::process::id());
            Some(Secret::new(format!("re: {}", message.expose())))
        })
        .unwrap();
        let askers: Vec<_> = (0..8)
            .map(|number| {
                let name = name.clone();
                thread::spawn(move || {
                    let question = format!("{number}{}", "ü".repeat(20_000));
                    let reply = ask(&name, &Secret::new(question.clone())).unwrap();
                    assert_eq!(reply.expose(), format!("re: {question}"));
                })
            })
            .collect();
        for asker in askers {
            asker.join().unwrap();
        }
    }

    #[test]
    fn the_name_cannot_be_taken_twice() {
        let name = name("twice");
        serve(&name, |_, _| None).unwrap();
        assert!(serve(&name, |_, _| None).is_err());
        assert!(ask(&name, &"no answer".into()).is_err());
    }

    #[test]
    fn oversized_and_cut_off_messages_are_rejected() {
        let huge = (LONGEST_MESSAGE + 1).to_le_bytes();
        assert!(read_message(&mut huge.as_slice()).is_err());
        let mut sent = Vec::new();
        write_message(&mut sent, &"hello".into()).unwrap();
        assert_eq!(
            read_message(&mut sent.as_slice()).unwrap().expose(),
            "hello"
        );
        assert!(read_message(&mut &sent[..6]).is_err());
    }
}
