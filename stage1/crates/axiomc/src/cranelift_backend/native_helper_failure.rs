//! Observe the first real helper failure without changing the Option pipeline.
use super::Function;

pub(super) fn record<T>(function: &Function, site: Option<&mut Option<Function>>, lowered: Option<T>) -> Option<T> {
    if lowered.is_none() && let Some(site) = site && site.is_none() { *site = Some(function.clone()); }
    lowered
}

#[cfg(test)]
mod tests {
    use super::*;
    fn helper(name: &str) -> Function {
        Function { name: name.into(), source_name: name.into(), path: "test.ax".into(), params: Vec::new(),
            return_ty: crate::mir::Type::Int, body: Vec::new(), is_property: false, is_async: false, is_extern: false,
            extern_abi: None, extern_library: None, line: 1, column: 1 }
    }
    #[test]
    fn recording_and_unobserved_option_pipelines_are_equal_and_short_circuit() {
        for failure in [None, Some(0), Some(1), Some(2)] {
            let helpers = [helper("first"), helper("second"), helper("third")];
            let mut observed = None; let mut calls = Vec::new();
            let actual: Option<Vec<_>> = helpers.iter().enumerate().map(|(i, f)| {
                calls.push(i); record(f, Some(&mut observed), (failure != Some(i)).then_some(i))
            }).collect();
            let expected: Option<Vec<_>> = (0..3).map(|i| (failure != Some(i)).then_some(i)).collect();
            assert_eq!(actual, expected); assert_eq!(calls.len(), failure.map_or(3, |i| i + 1));
            assert_eq!(observed.as_ref().map(|f| f.name.as_str()), failure.map(|i| helpers[i].name.as_str()));
            assert_eq!(record(&helpers[0], None, Some(7)), Some(7));
        }
    }
    #[test]
    fn existing_first_failure_is_never_overwritten() {
        let first = helper("first"); let mut observed = Some(first.clone());
        assert_eq!(record::<()>(&helper("later"), Some(&mut observed), None), None);
        assert_eq!(observed, Some(first));
    }
}
