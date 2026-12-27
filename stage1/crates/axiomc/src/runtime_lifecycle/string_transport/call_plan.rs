//! Proposed owned-string shape under the dynamic aggregate ABI v1 rules.
//! Plans are descriptive only. Reference moves still require lifecycle checks.

use super::{Diagnostic, OwnedString, SourceSpan, StringCallTransport, TransferKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallTarget<'a> {
    pub target_triple: &'a str,
    pub abi_profile: &'a str,
    pub pointer_width_bits: u16,
    pub byte_order: &'a str,
}

/// The data word is a field name and offset only, never a pointer or token.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StringCallPlan<'a> {
    pub target: CallTarget<'a>,
    pub field_names: [&'static str; 3],
    pub field_offsets_bytes: [u16; 3],
    pub size_bytes: u16,
    pub alignment_bytes: u16,
    pub argument_passing: &'static str,
    pub return_passing: &'static str,
    pub len: usize,
    pub capacity: usize,
}

impl StringCallTransport {
    /// Describe the current standalone value, not its cached capacity or a
    /// historical transfer. Actual transfers still perform their own checks.
    pub fn call_plan<'a>(
        &self,
        value: &OwnedString,
        target: CallTarget<'a>,
        span: SourceSpan,
    ) -> Result<StringCallPlan<'a>, Diagnostic> {
        if !matches!(
            (target.target_triple, target.abi_profile),
            ("x86_64-unknown-linux-gnu", "sysv64-v1") | ("aarch64-apple-darwin", "aapcs64-v1")
        ) || target.pointer_width_bits != 64
            || target.byte_order != "little"
        {
            return Err(Diagnostic::new("build", "unsupported owned-string call target")
                .with_span(span.line, span.column));
        }

        self.validate_standalone(value, span)?;
        let capacity = self.adapter.active_string_layout(value.owner, span)?;
        let word = target.pointer_width_bits / 8;
        // Three naturally aligned words always exceed v1's two-word direct limit.
        Ok(StringCallPlan {
            target,
            field_names: ["data", "len", "capacity"],
            field_offsets_bytes: [0, word, 2 * word],
            size_bytes: 3 * word,
            alignment_bytes: word,
            argument_passing: "indirect_pointer",
            return_passing: "caller_provided_storage",
            len: value.len,
            capacity,
        })
    }

    /// Qualify the live source before moving it. The existing transfer owns
    /// all borrow, frame and cleanup checks and preserves length and capacity.
    pub fn transfer_for_target<'a>(
        &mut self,
        kind: TransferKind,
        value: OwnedString,
        target: CallTarget<'a>,
        span: SourceSpan,
    ) -> Result<(OwnedString, StringCallPlan<'a>), Diagnostic> {
        let plan = self.call_plan(&value, target, span)?;
        let moved = self.transfer(kind, value, span)?;
        Ok((moved, plan))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod transfer_tests;
