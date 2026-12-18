use serde_json::Value;
use std::collections::VecDeque;
use tokio::sync::mpsc;
use tokio::task::{self, JoinSet};

use crate::ast::Node;
use crate::commit::generator::GeneratorSet;
use crate::commit::generator::PrimitiveEntry;
use crate::commit::{self, commitment};

use crate::errors::JcError;
use curve25519_dalek::constants::RISTRETTO_BASEPOINT_POINT;
use curve25519_dalek::ristretto::RistrettoPoint;
use curve25519_dalek::scalar::Scalar;
use rand_core::OsRng;
use sha2::{Digest, Sha256};

pub struct Commitment;

#[derive(Clone)]
pub struct CommitmentOpening {
    commitment: RistrettoPoint,
    z: Scalar,
    values: Vec<String>,
    value_scalars: Vec<Scalar>,
}

impl CommitmentOpening {
    pub fn commitment(&self) -> RistrettoPoint {
        self.commitment
    }

    pub fn z(&self) -> Scalar {
        self.z
    }

    pub fn into_parts(self) -> (RistrettoPoint, Scalar, Vec<String>, Vec<Scalar>) {
        (self.commitment, self.z, self.values, self.value_scalars)
    }
}

pub fn hash_value_to_scalar(value: &str) -> Scalar {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    let bytes: [u8; 32] = hasher.finalize().into();
    Scalar::from_bytes_mod_order(bytes)
}

fn compute_from_value_scalars(
    public_parameters: &impl GeneratorSet,
    value_scalars: impl IntoIterator<Item = Scalar>,
    z: &Scalar,
) -> RistrettoPoint {
    public_parameters
        .iter()
        .zip(value_scalars)
        .fold(z * public_parameters.h(), |commitment, (g_i, h_vi)| {
            commitment + h_vi * g_i
        })
}

impl Commitment {
    /// compute Pedersen Vector Commitment: C = h^z * Prod(g_i ^ H(v_i))
    ///
    ///
    /// - `generators`: Array of elliptic curve group elements [g_1, ... g_n] derived from the path-tree
    /// - `values`: Array of strings corresponding to the values of each leaf node [v_1, ... v_n]
    pub fn compute_vector_commitment(
        public_parameters: &impl GeneratorSet,
        values: &[String],
    ) -> Result<(RistrettoPoint, Scalar), JcError> {
        if public_parameters.len() != values.len() {
            return Err(JcError::Other(
                "The number of generators must match the number of values".to_string(),
            ));
        }

        let z = Scalar::random(&mut OsRng);
        let commitment = compute_from_value_scalars(
            public_parameters,
            values.iter().map(|value| hash_value_to_scalar(value)),
            &z,
        );
        Ok((commitment, z))
    }

    pub fn compute_vector_commitment_with_opening(
        public_parameters: &impl GeneratorSet,
        values: Vec<String>,
    ) -> Result<CommitmentOpening, JcError> {
        if public_parameters.len() != values.len() {
            return Err(JcError::Other(
                "The number of generators must match the number of values".to_string(),
            ));
        }

        // I. Select a random scalar z <- F (Ristretto255 scalar field)
        let z = Scalar::random(&mut OsRng);

        let value_scalars: Vec<Scalar> = values
            .iter()
            .map(|value| hash_value_to_scalar(value))
            .collect();
        let commitment =
            compute_from_value_scalars(public_parameters, value_scalars.iter().copied(), &z);

        Ok(CommitmentOpening {
            commitment,
            z,
            values,
            value_scalars,
        })
    }

    /// Compute Pedersen Vector Commitment using a given random scalar z
    pub fn compute_vector_commitment_with_z(
        public_parameters: &impl GeneratorSet,
        values: &[String],
        z: &Scalar,
    ) -> Result<RistrettoPoint, JcError> {
        if public_parameters.len() != values.len() {
            return Err(JcError::Other(
                "The number of generators must match the number of values".to_string(),
            ));
        }

        Ok(compute_from_value_scalars(
            public_parameters,
            values.iter().map(|value| hash_value_to_scalar(value)),
            z,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Node;
    use crate::commit::generator::GeneratorBuilder;
    use crate::commit::path_tree;

    #[test]
    fn test_full_commitment_pipeline() {
        // 1. Input JSON string
        let json_str = r#"{"identity": {"id": 1, "name": "Alice"}, "balance": {"CNY": 200,"USD": 150,"JNY": 100},"company":"SJTU"}"#;
        let ast = Node::parse_str(json_str).unwrap();
        let iv = b"init_vector";

        // 2. Extract paths and values
        println!("\n========== STEP 1: Extract Paths from Path-Tree ==========");
        let (path_hash_strings, leaf_values, _) = path_tree::extract_paths_and_values(&ast, iv);

        println!("Total leaf nodes: {}", path_hash_strings.len());
        for (i, (path, value)) in path_hash_strings.iter().zip(leaf_values.iter()).enumerate() {
            println!("Path{}: hash={}", i + 1, &path[..16.min(path.len())]);
            println!("  └─ Value: {}", value);
        }

        // 3. Generate generators (using path hash strings)
        println!("\n========== STEP 2: Generate Curve Points from Paths ==========");
        let generators_result = GeneratorBuilder::build_from_hashes(&path_hash_strings);
        assert!(generators_result.is_ok(), "Failed to build generators");
        let generators = generators_result.unwrap();

        println!("Generated {} generators:", generators.len());
        for (i, g) in generators.iter().enumerate() {
            println!("g{}: {:?}", i + 1, g);
        }

        // 4. Compute Pedersen Vector Commitment
        println!("\n========== STEP 3: Compute Pedersen Vector Commitment ==========");
        let commitment_result = Commitment::compute_vector_commitment(&generators, &leaf_values);
        assert!(commitment_result.is_ok(), "Failed to compute commitment");

        let (commitment, z) = commitment_result.unwrap();
        println!("Random mask z: {:?}", z);
        println!("Final Commitment C: {:?}", commitment);

        // 5. Summary output
        println!("\n========== SUMMARY ==========");
        println!("✓ Successfully computed Pedersen Vector Commitment");
        println!("  - Input JSON: {}", json_str);
        println!("  - Leaf nodes processed: {}", leaf_values.len());
        println!(
            "  - Commitment value computed with {} generators",
            generators.len()
        );
    }
}
