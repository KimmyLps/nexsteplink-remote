//! Diffie-Hellman groups, by the numbers that IKE gives them.

use super::super::crypto::random;
use crypto_bigint::{
    BoxedUint, Odd,
    modular::{BoxedMontyForm, BoxedMontyParams},
};
use ring::{agreement, rand::SystemRandom};

/// Long enough for the biggest group here.
const EXPONENT: usize = 48;

// RFC 3526.
const MODP_1536: &str = "\
    FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74\
    020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437\
    4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED\
    EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF05\
    98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB\
    9ED529077096966D670C354E4ABC9804F1746C08CA237327FFFFFFFFFFFFFFFF";

const MODP_2048: &str = "\
    FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74\
    020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437\
    4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED\
    EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF05\
    98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB\
    9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B\
    E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF695581718\
    3995497CEA956AE515D2261898FA051015728E5A8AACAA68FFFFFFFFFFFFFFFF";

const MODP_3072: &str = "\
    FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74\
    020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437\
    4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED\
    EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF05\
    98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB\
    9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B\
    E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF695581718\
    3995497CEA956AE515D2261898FA051015728E5A8AAAC42DAD33170D04507A33\
    A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7\
    ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864\
    D87602733EC86A64521F2B18177B200CBBE117577A615D6C770988C0BAD946E2\
    08E24FA074E5AB3143DB5BFCE0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF";

const MODP_4096: &str = "\
    FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74\
    020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437\
    4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED\
    EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF05\
    98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB\
    9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B\
    E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF695581718\
    3995497CEA956AE515D2261898FA051015728E5A8AAAC42DAD33170D04507A33\
    A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7\
    ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864\
    D87602733EC86A64521F2B18177B200CBBE117577A615D6C770988C0BAD946E2\
    08E24FA074E5AB3143DB5BFCE0FD108E4B82D120A92108011A723C12A787E6D7\
    88719A10BDBA5B2699C327186AF4E23C1A946834B6150BDA2583E9CA2AD44CE8\
    DBBBC2DB04DE8EF92E8EFC141FBECAA6287C59474E6BC05D99B2964FA090C3A2\
    233BA186515BE7ED1F612970CEE2D7AFB81BDD762170481CD0069127D5B05AA9\
    93B4EA988D8FDDC186FFB7DC90A6C08F4DF435C934063199FFFFFFFFFFFFFFFF";

enum Private {
    Curve(agreement::EphemeralPrivateKey),
    Modp {
        exponent: BoxedUint,
        params: BoxedMontyParams,
    },
}

/// Our half of an exchange.
pub(super) struct Half {
    pub group: u16,
    pub public: Vec<u8>,
    private: Private,
}

fn curve(group: u16) -> Option<&'static agreement::Algorithm> {
    Some(match group {
        19 => &agreement::ECDH_P256,
        20 => &agreement::ECDH_P384,
        31 => &agreement::X25519,
        _ => return None,
    })
}

fn modp(group: u16) -> Option<(&'static str, u32)> {
    Some(match group {
        5 => (MODP_1536, 1536),
        14 => (MODP_2048, 2048),
        15 => (MODP_3072, 3072),
        16 => (MODP_4096, 4096),
        _ => return None,
    })
}

impl Half {
    /// `None` for a group that isn't supported.
    pub(super) fn new(group: u16) -> Option<Self> {
        if let Some(algorithm) = curve(group) {
            let private =
                agreement::EphemeralPrivateKey::generate(algorithm, &SystemRandom::new()).ok()?;
            let public = private.compute_public_key().ok()?;
            let public = public.as_ref();
            // IKE leaves out the byte that says that both coordinates follow.
            let public = if group == 31 { public } else { &public[1..] };
            return Some(Self {
                group,
                public: public.to_vec(),
                private: Private::Curve(private),
            });
        }
        let (prime, bits) = modp(group)?;
        let prime = BoxedUint::from_be_hex(prime, bits).into_option()?;
        let params = BoxedMontyParams::new_vartime(Odd::new(prime).into_option()?);
        let exponent = BoxedUint::from_be_slice(&random::<EXPONENT>(), EXPONENT as u32 * 8).ok()?;
        let base = BoxedMontyForm::new(BoxedUint::from_be_slice(&[2], bits).ok()?, &params);
        let public = base.pow(&exponent).retrieve();
        Some(Self {
            group,
            public: public.to_be_bytes().into_vec(),
            private: Private::Modp { exponent, params },
        })
    }

    /// The secret shared with the owner of `public`. `None` when that isn't a proper key.
    pub(super) fn agree(self, public: &[u8]) -> Option<Vec<u8>> {
        match self.private {
            Private::Curve(private) => {
                let full = match self.group {
                    31 => public.to_vec(),
                    _ => [&[4], public].concat(),
                };
                let peer = agreement::UnparsedPublicKey::new(curve(self.group)?, full);
                agreement::agree_ephemeral(private, &peer, <[u8]>::to_vec).ok()
            }
            Private::Modp { exponent, params } => {
                let bits = params.bits_precision();
                if public.len() * 8 != bits as usize {
                    return None;
                }
                let public = BoxedUint::from_be_slice(public, bits).ok()?;
                // One, zero and minus one would give away the secret.
                let one = BoxedUint::one_with_precision(bits);
                let last = params.modulus().as_ref().wrapping_sub(&one);
                if public <= one || public >= last {
                    return None;
                }
                let secret = BoxedMontyForm::new(public, &params).pow(&exponent);
                Some(secret.retrieve().to_be_bytes().into_vec())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::vpn::DH_GROUPS;

    #[test]
    fn both_sides_find_the_same_secret() {
        for group in DH_GROUPS {
            let (one, other) = (Half::new(group).unwrap(), Half::new(group).unwrap());
            let (to_one, to_other) = (other.public.clone(), one.public.clone());
            let secret = one.agree(&to_one).unwrap();
            assert_eq!(secret, other.agree(&to_other).unwrap(), "group {group}");
        }
        assert!(Half::new(2).is_none());
    }

    #[test]
    fn keys_that_give_the_secret_away_are_refused() {
        for (group, bytes) in [(5, 192), (14, 256)] {
            let prime = modp(group).unwrap().0;
            let mut one = vec![0; bytes];
            one[bytes - 1] = 1;
            let mut last: Vec<u8> = (0..bytes)
                .map(|at| u8::from_str_radix(&prime[at * 2..at * 2 + 2], 16).unwrap())
                .collect();
            last[bytes - 1] -= 1;
            for public in [vec![0; bytes], one, last, vec![2; bytes - 1]] {
                assert!(Half::new(group).unwrap().agree(&public).is_none());
            }
        }
    }
}
