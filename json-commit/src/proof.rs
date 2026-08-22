use curve25519_dalek::ristretto::RistrettoPoint;
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::constants::RISTRETTO_BASEPOINT_POINT;
use curve25519_dalek::traits::Identity;
use rand_core::OsRng;
use sha2::{Sha256, Digest};
use crate::errors::JcError;

/// Hash a string value to a scalar on the curve
pub fn hash_value_to_scalar(value: &str) -> Scalar {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    let bytes: [u8; 32] = hasher.finalize().into();
    Scalar::from_bytes_mod_order(bytes)
}

/// prover
pub struct Prover {
    generators: Vec<RistrettoPoint>,
    values: Vec<String>,
    paths: Vec<String>,
    readable_paths: Vec<Vec<String>>,
    commitment: RistrettoPoint,
    z: Scalar,
}

impl Prover {
    pub fn new(
        generators: Vec<RistrettoPoint>,
        values: Vec<String>,
        paths: Vec<String>,
        readable_paths: Vec<Vec<String>>,
        commitment: RistrettoPoint,
        z: Scalar,
    ) -> Self {
        Self {
            generators,
            values,
            paths,
            readable_paths,
            commitment,
            z,
        }
    }

    /// Step (2): P package ctx and computes beta, s, e, e1, c_r
    pub fn prove(
        &self,
        sc_indices: &[usize],
        k: RistrettoPoint,
    ) -> Result<(Scalar, Scalar, Scalar, Scalar, RistrettoPoint, Vec<(usize, String, String, Vec<String>, RistrettoPoint)>), JcError> {
        let h = RISTRETTO_BASEPOINT_POINT;

        for &i in sc_indices {
            if i >= self.generators.len() || i >= self.values.len() {
                return Err(JcError::Other(format!("Index {} out of bounds", i)));
            }
        }

        let sum_opened: RistrettoPoint = sc_indices
            .iter()
            .map(|&i| {
                let h_vi = hash_value_to_scalar(&self.values[i]);
                &h_vi * &self.generators[i]
            })
            .fold(RistrettoPoint::identity(), |a, b| a + b);

        let r = Scalar::random(&mut OsRng);
        let e1 = Scalar::random(&mut OsRng);
        let s = Scalar::random(&mut OsRng);
        let z1 = Scalar::random(&mut OsRng);

        let z2 = self.z - z1;
        let alpha1 = r * h;
        let alpha2 = s * h - e1 * k;
        let c_r = z2 * h + self.commitment - sum_opened;

        let mut hasher = Sha256::new();
        hasher.update(h.compress().as_bytes()); // pp
        hasher.update(self.commitment.compress().as_bytes()); // C
        for &i in sc_indices {
            hasher.update(self.generators[i].compress().as_bytes());
            hasher.update((i as u64).to_le_bytes());
            hasher.update(self.values[i].as_bytes());
        } // I, {v_j}
        hasher.update(k.compress().as_bytes()); // k
        
        hasher.update(alpha1.compress().as_bytes());
        hasher.update(alpha2.compress().as_bytes());
        
        let e_bytes: [u8; 32] = hasher.finalize().into();
        let e = Scalar::from_bytes_mod_order(e_bytes);

        let e2 = e - e1;
        let beta = r - z2 * e2; 

        let opened_items = sc_indices.iter().map(|&i| {
            (i, self.values[i].clone(), self.paths[i].clone(), self.readable_paths[i].clone(), self.generators[i].clone())
        }).collect();

        Ok((beta, s, e, e1, c_r, opened_items))
    }
}

/// verifier
pub struct Verifier {
    commitment: RistrettoPoint,
    sc_indices: Vec<usize>,
    k: Option<RistrettoPoint>,
}

impl Verifier {
    pub fn new(commitment: RistrettoPoint) -> Self {
        Self {
            commitment,
            sc_indices: Vec::new(),
            k: None,
        }
    }

    /// Step (1): V chooses the set of index I, and sends k <- h^tau to P
    pub fn select_index(&mut self, sc_indices: Vec<usize>) -> (Vec<usize>, RistrettoPoint) {
        self.sc_indices = sc_indices.clone();
        let tau = Scalar::random(&mut OsRng);
        let k = tau * RISTRETTO_BASEPOINT_POINT;
        self.k = Some(k);
        (sc_indices, k)
    }

    /// Step (3): V verifies the proof
    pub fn verify(
        &self,
        beta: Scalar,
        s: Scalar,
        e: Scalar,
        e1: Scalar,
        c_r: RistrettoPoint,
        opened_items: &[(usize, String, String, Vec<String>, RistrettoPoint)]
    ) -> Result<bool, JcError> {
        let h = RISTRETTO_BASEPOINT_POINT;
        let k = self.k.as_ref().ok_or_else(|| JcError::Other("Challenge k not found".into()))?;

        if opened_items.len() != self.sc_indices.len() {
            return Err(JcError::Other("Mismatch in opened items length".into()));
        }

        let all_paths: Vec<String> = opened_items.iter().map(|(_, _, path_i, _, _)| path_i.clone()).collect();
        let expected_generators = crate::commit::generator::GeneratorBuilder::build_from_hashes(&all_paths)?;

        if expected_generators.len() != opened_items.len() {
            return Err(JcError::Other("Generator count mismatch".into()));
        }

        let mut sum_sc = RistrettoPoint::identity();
        for ((_, v_i, _, _, g_i), expected_g_i) in opened_items.iter().zip(expected_generators.iter()) {
            if expected_g_i != g_i {
                return Ok(false);
            }
            let h_vi = hash_value_to_scalar(v_i);
            sum_sc = sum_sc + &h_vi * g_i;
        }

        let x = c_r - self.commitment + sum_sc;
        let e2 = e - e1;
        
        // alpha1 = beta * h + e2 * X
        let expected_alpha1 = beta * h + e2 * x;
        
        // alpha2 = s * h - e1 * K
        let expected_alpha2 = s * h - e1 * k;

        // Recompute e = H(...)
        let mut hasher = Sha256::new();
        hasher.update(h.compress().as_bytes()); // pp
        hasher.update(self.commitment.compress().as_bytes()); // C
        for (idx, v_i, _, _, g_i) in opened_items {
            hasher.update(g_i.compress().as_bytes());
            hasher.update((*idx as u64).to_le_bytes());
            hasher.update(v_i.as_bytes());
        } // I, {v_j}
        hasher.update(k.compress().as_bytes()); // k
        
        hasher.update(expected_alpha1.compress().as_bytes());
        hasher.update(expected_alpha2.compress().as_bytes());
        let expected_e_bytes: [u8; 32] = hasher.finalize().into();
        let expected_e = Scalar::from_bytes_mod_order(expected_e_bytes);

        Ok(e == expected_e)
    }
}
