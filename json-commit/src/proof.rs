use crate::commit::commitment::CommitmentOpening;
use crate::commit::generator::PublicParameters;
use crate::errors::JcError;
use curve25519_dalek::ristretto::RistrettoPoint;
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::Identity;
use rand_core::OsRng;
use sha2::{Digest, Sha256};

pub type HiddenResponse = (usize, Scalar);
pub type DisclosedPath = (usize, Vec<String>);
pub type DisclosedValue = (usize, String);
pub type SelectiveDisclosureProof = (
    Scalar,
    Scalar,
    Scalar,
    Scalar,
    Vec<HiddenResponse>,
    Vec<DisclosedPath>,
);
pub type ProverMessage = (SelectiveDisclosureProof, Vec<DisclosedValue>);

/// Hash a string value to a scalar on the curve
pub fn hash_value_to_scalar(value: &str) -> Scalar {
    crate::commit::commitment::hash_value_to_scalar(value)
}

/// prover
pub struct Prover {
    public_parameters: PublicParameters,
    values: Vec<String>,
    value_scalars: Vec<Scalar>,
    paths: Vec<String>,
    readable_paths: Vec<Vec<String>>,
    commitment: RistrettoPoint,
    z: Scalar,
}

impl Prover {
    pub fn from_opening(
        public_parameters: impl Into<PublicParameters>,
        paths: Vec<String>,
        readable_paths: Vec<Vec<String>>,
        opening: CommitmentOpening,
    ) -> Self {
        let (commitment, z, values, value_scalars) = opening.into_parts();
        Self {
            public_parameters: public_parameters.into(),
            values,
            value_scalars,
            paths,
            readable_paths,
            commitment,
            z,
        }
    }

    pub fn new(
        public_parameters: impl Into<PublicParameters>,
        values: Vec<String>,
        paths: Vec<String>,
        readable_paths: Vec<Vec<String>>,
        commitment: RistrettoPoint,
        z: Scalar,
    ) -> Self {
        let value_scalars = values
            .iter()
            .map(|value| hash_value_to_scalar(value))
            .collect();
        Self {
            public_parameters: public_parameters.into(),
            values,
            value_scalars,
            paths,
            readable_paths,
            commitment,
            z,
        }
    }

    /// Step (2): P computes one response for z and each undisclosed value.
    pub fn prove(&self, sc_indices: &[usize], k: RistrettoPoint) -> Result<ProverMessage, JcError> {
        let h = self.public_parameters.h();

        if self.public_parameters.len() != self.values.len()
            || self.values.len() != self.value_scalars.len()
            || self.values.len() != self.paths.len()
            || self.paths.len() != self.readable_paths.len()
        {
            return Err(JcError::Other("Inconsistent prover input lengths".into()));
        }

        let mut disclosed = vec![false; self.public_parameters.len()];
        for &i in sc_indices {
            if i >= self.public_parameters.len() || i >= self.values.len() {
                return Err(JcError::Other(format!("Index {} out of bounds", i)));
            }
            if disclosed[i] {
                return Err(JcError::Other(format!("Duplicate disclosed index {}", i)));
            }
            disclosed[i] = true;
        }

        let r = Scalar::random(&mut OsRng);
        let e1 = Scalar::random(&mut OsRng);
        let s = Scalar::random(&mut OsRng);
        let hidden_randomness: Vec<(usize, Scalar)> = disclosed
            .iter()
            .enumerate()
            .filter(|(_, is_disclosed)| !**is_disclosed)
            .map(|(i, _)| (i, Scalar::random(&mut OsRng)))
            .collect();

        let alpha1 = hidden_randomness.iter().fold(r * h, |acc, (i, r_i)| {
            acc + r_i * self.public_parameters[*i]
        });
        let alpha2 = s * h - e1 * k;

        let mut hasher = Sha256::new();
        hasher.update(self.public_parameters.transcript_digest());
        hasher.update(self.commitment.compress().as_bytes());
        for &i in sc_indices {
            hasher.update((i as u64).to_le_bytes());
            hasher.update(self.values[i].as_bytes());
        }
        hasher.update(k.compress().as_bytes());
        hasher.update(alpha1.compress().as_bytes());
        hasher.update(alpha2.compress().as_bytes());

        let e_bytes: [u8; 32] = hasher.finalize().into();
        let e = Scalar::from_bytes_mod_order(e_bytes);

        let e2 = e - e1;
        let beta = r - self.z * e2;
        let hidden_responses = hidden_randomness
            .into_iter()
            .map(|(i, r_i)| (i, r_i - e2 * self.value_scalars[i]))
            .collect();

        let disclosed_paths = sc_indices
            .iter()
            .map(|&i| (i, self.readable_paths[i].clone()))
            .collect();
        let disclosed_values = sc_indices
            .iter()
            .map(|&i| (i, self.values[i].clone()))
            .collect();

        let proof = (beta, s, e, e1, hidden_responses, disclosed_paths);
        Ok((proof, disclosed_values))
    }
}

/// verifier
pub struct Verifier {
    commitment: RistrettoPoint,
    public_parameters: PublicParameters,
    sc_indices: Vec<usize>,
    k: Option<RistrettoPoint>,
}

impl Verifier {
    pub fn new(commitment: RistrettoPoint, public_parameters: impl Into<PublicParameters>) -> Self {
        Self {
            commitment,
            public_parameters: public_parameters.into(),
            sc_indices: Vec::new(),
            k: None,
        }
    }

    /// Step (1): V chooses the set of index I, and sends k <- h^tau to P
    pub fn select_index(&mut self, sc_indices: Vec<usize>) -> (Vec<usize>, RistrettoPoint) {
        self.sc_indices = sc_indices.clone();
        let tau = Scalar::random(&mut OsRng);
        let k = tau * self.public_parameters.h();
        self.k = Some(k);
        (sc_indices, k)
    }

    /// Step (3): V verifies the proof
    pub fn verify(
        &self,
        proof: &SelectiveDisclosureProof,
        disclosed_values: &[DisclosedValue],
    ) -> Result<bool, JcError> {
        let h = self.public_parameters.h();
        let (beta, s, e, e1, hidden_responses, disclosed_paths) = proof;
        let k = self
            .k
            .as_ref()
            .ok_or_else(|| JcError::Other("Challenge k not found".into()))?;

        if disclosed_paths.len() != self.sc_indices.len()
            || disclosed_values.len() != self.sc_indices.len()
        {
            return Err(JcError::Other("Mismatch in disclosed items length".into()));
        }

        let mut disclosed = vec![false; self.public_parameters.len()];
        for ((&expected_index, (path_index, _)), (value_index, _)) in self
            .sc_indices
            .iter()
            .zip(disclosed_paths)
            .zip(disclosed_values)
        {
            if expected_index >= self.public_parameters.len()
                || expected_index != *path_index
                || expected_index != *value_index
            {
                return Ok(false);
            }
            if disclosed[expected_index] {
                return Ok(false);
            }
            disclosed[expected_index] = true;
        }

        let all_paths: Option<Vec<String>> = disclosed_paths
            .iter()
            .map(|(_, path_i)| crate::commit::path_tree::compute_path_hash_from_readable(path_i))
            .collect();
        let Some(all_paths) = all_paths else {
            return Ok(false);
        };
        let expected_generators =
            crate::commit::generator::GeneratorBuilder::build_from_hashes(&all_paths)?;

        if expected_generators.len() != disclosed_paths.len() {
            return Err(JcError::Other("Generator count mismatch".into()));
        }

        let mut sum_sc = RistrettoPoint::identity();
        for (((index, _), (_, v_i)), expected_g_i) in disclosed_paths
            .iter()
            .zip(disclosed_values)
            .zip(expected_generators.iter())
        {
            if expected_g_i != &self.public_parameters[*index] {
                return Ok(false);
            }
            let h_vi = hash_value_to_scalar(v_i);
            sum_sc = sum_sc + h_vi * expected_g_i;
        }

        let expected_hidden_indices: Vec<usize> = disclosed
            .iter()
            .enumerate()
            .filter(|(_, is_disclosed)| !**is_disclosed)
            .map(|(i, _)| i)
            .collect();
        if hidden_responses.len() != expected_hidden_indices.len() {
            return Ok(false);
        }

        let e2 = e - e1;
        let mut expected_alpha1 = beta * h;
        for (&expected_index, (actual_index, beta_i)) in
            expected_hidden_indices.iter().zip(hidden_responses)
        {
            if expected_index != *actual_index {
                return Ok(false);
            }
            expected_alpha1 += beta_i * self.public_parameters[*actual_index];
        }
        expected_alpha1 += e2 * (self.commitment - sum_sc);

        let expected_alpha2 = s * h - e1 * k;

        let mut hasher = Sha256::new();
        hasher.update(self.public_parameters.transcript_digest());
        hasher.update(self.commitment.compress().as_bytes());
        for (idx, v_i) in disclosed_values {
            hasher.update((*idx as u64).to_le_bytes());
            hasher.update(v_i.as_bytes());
        }
        hasher.update(k.compress().as_bytes());
        hasher.update(expected_alpha1.compress().as_bytes());
        hasher.update(expected_alpha2.compress().as_bytes());
        let expected_e_bytes: [u8; 32] = hasher.finalize().into();
        let expected_e = Scalar::from_bytes_mod_order(expected_e_bytes);

        Ok(*e == expected_e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commit::commitment::Commitment;
    use crate::commit::generator::GeneratorBuilder;

    fn fixture() -> (
        Vec<RistrettoPoint>,
        Vec<String>,
        Vec<Vec<String>>,
        RistrettoPoint,
        CommitmentOpening,
    ) {
        let values = vec!["Alice".into(), "42".into(), "active".into()];
        let readable_paths = vec![
            vec!["iv".into(), "a".into()],
            vec!["iv".into(), "b".into()],
            vec!["iv".into(), "c".into()],
        ];
        let paths: Vec<String> = readable_paths
            .iter()
            .map(|path| crate::commit::path_tree::compute_path_hash_from_readable(path).unwrap())
            .collect();
        let generators = GeneratorBuilder::build_from_hashes(&paths).unwrap();
        let opening =
            Commitment::compute_vector_commitment_with_opening(&generators, values).unwrap();
        let commitment = opening.commitment();
        (generators, paths, readable_paths, commitment, opening)
    }

    #[test]
    fn selective_disclosure_protocol_accepts_valid_proofs_and_rejects_tampering() {
        for disclosed_indices in [vec![], vec![2, 0], vec![0, 1, 2]] {
            let (generators, paths, readable_paths, commitment, opening) = fixture();
            let prover = Prover::from_opening(generators.clone(), paths, readable_paths, opening);
            let mut verifier = Verifier::new(commitment, generators);
            let (selected_indices, k) = verifier.select_index(disclosed_indices.clone());
            let (proof, disclosed_values) = prover.prove(&selected_indices, k).unwrap();

            assert_eq!(proof.5.len(), disclosed_indices.len());
            assert_eq!(disclosed_values.len(), disclosed_indices.len());
            assert_eq!(
                proof.4.len(),
                prover.public_parameters.len() - disclosed_indices.len()
            );
            assert!(verifier.verify(&proof, &disclosed_values).unwrap());

            let mut tampered = proof.clone();
            tampered.0 += Scalar::ONE;
            assert!(!verifier.verify(&tampered, &disclosed_values).unwrap());

            let mut tampered = proof.clone();
            tampered.1 += Scalar::ONE;
            assert!(!verifier.verify(&tampered, &disclosed_values).unwrap());

            let mut tampered = proof.clone();
            tampered.2 += Scalar::ONE;
            assert!(!verifier.verify(&tampered, &disclosed_values).unwrap());

            let mut tampered = proof.clone();
            tampered.3 += Scalar::ONE;
            assert!(!verifier.verify(&tampered, &disclosed_values).unwrap());

            if !proof.4.is_empty() {
                let mut tampered = proof.clone();
                tampered.4[0].1 += Scalar::ONE;
                assert!(!verifier.verify(&tampered, &disclosed_values).unwrap());

                let mut missing = proof.clone();
                missing.4.pop();
                assert!(!verifier.verify(&missing, &disclosed_values).unwrap());

                let mut wrong_index = proof.clone();
                wrong_index.4[0].0 = prover.public_parameters.len();
                assert!(!verifier.verify(&wrong_index, &disclosed_values).unwrap());
            }

            if !disclosed_values.is_empty() {
                let mut wrong_value = disclosed_values.clone();
                wrong_value[0].1.push_str("-tampered");
                assert!(!verifier.verify(&proof, &wrong_value).unwrap());

                let mut wrong_path = proof.clone();
                wrong_path.5[0].1.push("tampered".into());
                assert!(!verifier.verify(&wrong_path, &disclosed_values).unwrap());

                let mut wrong_path_index = proof.clone();
                wrong_path_index.5[0].0 = prover.public_parameters.len();
                assert!(
                    !verifier
                        .verify(&wrong_path_index, &disclosed_values)
                        .unwrap()
                );

                let mut wrong_value_index = disclosed_values.clone();
                wrong_value_index[0].0 = prover.public_parameters.len();
                assert!(!verifier.verify(&proof, &wrong_value_index).unwrap());
            }
        }

        let (generators, paths, readable_paths, commitment, opening) = fixture();
        let prover = Prover::from_opening(generators.clone(), paths, readable_paths, opening);
        let mut verifier = Verifier::new(commitment, generators);
        let (indices, k) = verifier.select_index(vec![0, 0]);
        assert!(prover.prove(&indices, k).is_err());
    }
}
