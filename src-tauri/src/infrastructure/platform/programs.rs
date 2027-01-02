//! Who is at the other end of a connection from this same computer.

use crate::application::ports::LocalPrograms;
use std::net::SocketAddr;

/// Lets in the programs of the user who runs the app, and nobody else signed in on this computer.
pub struct SameUser;

impl LocalPrograms for SameUser {
    fn may_enter(&self, from: SocketAddr, to: SocketAddr) -> bool {
        system::may_enter(from, to)
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::SocketAddr;
    use std::{fs, net::IpAddr};

    const ESTABLISHED: &str = "01";

    pub(super) fn may_enter(from: SocketAddr, to: SocketAddr) -> bool {
        use std::os::unix::fs::MetadataExt;
        let Ok(own) = fs::metadata("/proc/self") else {
            return false;
        };
        // Some programs reach 127.0.0.1 through the newer protocol, which has its own list.
        ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|path| {
            fs::read_to_string(path).is_ok_and(|table| is_from(&table, own.uid(), from, to))
        })
    }

    /// Whether the system's list of connections says that this one belongs to `user`, or to the
    /// administrator, who can do everything anyway.
    fn is_from(table: &str, user: u32, from: SocketAddr, to: SocketAddr) -> bool {
        table.lines().skip(1).any(|line| {
            let mut fields = line.split_whitespace().skip(1);
            let ends = [fields.next().and_then(read), fields.next().and_then(read)];
            let (state, owner) = (fields.next(), fields.nth(3));
            // One that its program has closed counts as the administrator's.
            let is_open = state == Some(ESTABLISHED);
            ends == [Some(from), Some(to)]
                && owner
                    .and_then(|owner| owner.parse().ok())
                    .is_some_and(|owner: u32| owner == user || (owner == 0 && is_open))
        })
    }

    /// `0100007F:9C40`, where every four bytes are in the order of this computer.
    fn read(text: &str) -> Option<SocketAddr> {
        let (address, port) = text.split_once(':')?;
        let words = address.as_bytes().chunks(8).map(|word| {
            let word = std::str::from_utf8(word).ok()?;
            Some(u32::from_str_radix(word, 16).ok()?.to_ne_bytes())
        });
        let bytes = words.collect::<Option<Vec<_>>>()?.concat();
        let address = match <[u8; 4]>::try_from(bytes.as_slice()) {
            Ok(four) => IpAddr::from(four),
            Err(_) => IpAddr::from(<[u8; 16]>::try_from(bytes).ok()?).to_canonical(),
        };
        Some((address, u16::from_str_radix(port, 16).ok()?).into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const TABLE: &str = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:6DC4 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 91 1 0 100 0 0 10 0
   1: 0100007F:6DC4 0100007F:9C40 01 00000000:00000000 00:00000000 00000000  1000        0 92 1 0 20 4 30 10 -1
   2: 0100007F:9C40 0100007F:6DC4 01 00000000:00000000 00:00000000 00000000  1001        0 93 1 0 20 4 30 10 -1
   3: 0100007F:9C41 0100007F:6DC4 01 00000000:00000000 00:00000000 00000000     0        0 94 1 0 20 4 30 10 -1
   4: 0100007F:9C42 0100007F:6DC4 05 00000000:00000000 00:00000000 00000000     0        0 0 1 0 20 4 30 10 -1
";
        const TABLE_6: &str = "\
  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0000000000000000FFFF00000100007F:9C43 0000000000000000FFFF00000100007F:6DC4 01 00000000:00000000 00:00000000 00000000  1000        0 95 1 0 20 4 30 10 -1
";

        fn enters(table: &str, from: u16) -> bool {
            let at = |port| SocketAddr::from(([127, 0, 0, 1], port));
            is_from(table, 1000, at(from), at(28100))
        }

        #[test]
        fn only_the_same_user_and_the_administrator_enter() {
            assert!(!enters(TABLE, 40000), "another user");
            assert!(enters(TABLE, 40001), "the administrator");
            assert!(!enters(TABLE, 40002), "closed already, so nobody's");
            assert!(!enters(TABLE, 40003), "not in the list");
            assert!(enters(TABLE_6, 40003), "through the newer protocol");
        }
    }
}

#[cfg(windows)]
mod system {
    use super::SocketAddr;
    use std::{
        net::{IpAddr, Ipv4Addr, Ipv6Addr},
        ptr,
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
        NetworkManagement::IpHelper::{
            GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
            TCP_TABLE_OWNER_PID_ALL,
        },
        Networking::WinSock::{AF_INET, AF_INET6},
        System::RemoteDesktop::ProcessIdToSessionId,
    };

    /// Everybody signed in has a session of their own, and so do the programs that run without
    /// anybody.
    pub(super) fn may_enter(from: SocketAddr, to: SocketAddr) -> bool {
        let own = session(std::process::id());
        own.is_some() && program(from, to).and_then(session) == own
    }

    fn session(program: u32) -> Option<u32> {
        let mut session = 0;
        // SAFETY: the number is written to a place that lives through the call.
        (unsafe { ProcessIdToSessionId(program, &mut session) } != 0).then_some(session)
    }

    /// The program that holds that end of the connection.
    fn program(from: SocketAddr, to: SocketAddr) -> Option<u32> {
        let old = rows::<MIB_TCPROW_OWNER_PID>(AF_INET)
            .into_iter()
            .map(|row| {
                let ip = |bits: u32| IpAddr::from(Ipv4Addr::from(bits.to_ne_bytes()));
                let near = (ip(row.dwLocalAddr), row.dwLocalPort);
                (
                    near,
                    (ip(row.dwRemoteAddr), row.dwRemotePort),
                    row.dwOwningPid,
                )
            });
        // Some programs reach 127.0.0.1 through the newer protocol, which has its own list.
        let new = rows::<MIB_TCP6ROW_OWNER_PID>(AF_INET6)
            .into_iter()
            .map(|row| {
                let ip = |bytes: [u8; 16]| Ipv6Addr::from(bytes).to_canonical();
                let near = (ip(row.ucLocalAddr), row.dwLocalPort);
                (
                    near,
                    (ip(row.ucRemoteAddr), row.dwRemotePort),
                    row.dwOwningPid,
                )
            });
        // Only the lower half of a port is set, in the order of the network.
        let whole = |(ip, port): (IpAddr, u32)| SocketAddr::from((ip, u16::from_be(port as u16)));
        old.chain(new)
            .find(|(near, far, _)| whole(*near) == from && whole(*far) == to)
            .map(|(_, _, program)| program)
    }

    /// The system's list of connections. `Row` must be the kind of row that belongs to `family`.
    fn rows<Row: Copy>(family: u16) -> Vec<Row> {
        let mut size = 32 * 1024;
        // It may grow between two calls.
        for _ in 0..5 {
            // Whole numbers, so that the rows are where such numbers may be.
            let mut table = vec![0u32; (size as usize).div_ceil(4)];
            // SAFETY: `table` has room for `size` bytes.
            let result = unsafe {
                GetExtendedTcpTable(
                    table.as_mut_ptr().cast(),
                    &mut size,
                    0,
                    family.into(),
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                )
            };
            if result == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if result != NO_ERROR {
                break;
            }
            let room = (table.len() * 4 - 4) / size_of::<Row>();
            let count = (table[0] as usize).min(room);
            // SAFETY: the rows follow the count, consist of numbers only, and `count` of them fit.
            return (0..count)
                .map(|at| unsafe {
                    ptr::read_unaligned(table.as_ptr().add(1).cast::<Row>().add(at))
                })
                .collect();
        }
        tracing::warn!("the list of connections could not be read");
        Vec::new()
    }
}

/// Not told apart here yet.
#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    pub(super) fn may_enter(_: super::SocketAddr, _: super::SocketAddr) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    #[test]
    fn this_program_enters() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let to = listener.local_addr().unwrap();
        for host in ["127.0.0.1", "::ffff:127.0.0.1"] {
            // A computer without the newer protocol has no such way in.
            let Ok(_near) = TcpStream::connect((host, to.port())) else {
                continue;
            };
            let (_, from) = listener.accept().unwrap();
            assert!(SameUser.may_enter(from, to), "{host}");
        }
    }

    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    fn a_connection_that_nobody_has_does_not_enter() {
        let at = |port| SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        assert!(!SameUser.may_enter(at(1), at(2)));
    }
}
