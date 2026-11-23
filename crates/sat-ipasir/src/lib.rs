//! IPASIR version 1 interface. Panics abort rather than unwind across the C ABI.
//!
//! The caller must supply a live handle returned by `ipasir_init` and must not
//! access it concurrently or reenter it from a callback. Null handles and invalid
//! literal values are ignored. Other violations of the IPASIR contract are not
//! supported.
use sat_cdcl::{Config, Solver};
use sat_types::{Lit, Status};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};
use std::sync::{Arc, RwLock};

struct Context {
    solver: Solver,
    clause: Vec<Lit>,
    assumptions: Vec<Lit>,
    status: Option<Status>,
    variables: HashMap<u32, u32>,
    external_variables: Arc<RwLock<Vec<u32>>>,
}

impl Context {
    fn intern(&mut self, literal: Lit) -> Lit {
        let external = literal.var().index() as u32 + 1;
        let dense = *self.variables.entry(external).or_insert_with(|| {
            let mut reverse = self.external_variables.write().unwrap();
            let dense = reverse.len() as u32;
            reverse.push(external);
            dense
        });
        Lit::from_code(2 * dense + u32::from(literal.is_negative()))
    }

    fn lookup(&self, literal: Lit) -> Option<Lit> {
        let external = literal.var().index() as u32 + 1;
        self.variables.get(&external).map(|&dense| Lit::from_code(2 * dense + u32::from(literal.is_negative())))
    }
}

// SAFETY: `ptr` must be a live, uniquely borrowed handle from `ipasir_init`.
unsafe fn context<'a>(ptr: *mut c_void) -> Option<&'a mut Context> {
    // SAFETY: upheld by the caller; `as_mut` also handles null.
    unsafe { ptr.cast::<Context>().as_mut() }
}

#[unsafe(no_mangle)]
pub extern "C" fn ipasir_signature() -> *const c_char {
    c"sat-ipasir 0.1.0".as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn ipasir_init() -> *mut c_void {
    Box::into_raw(Box::new(Context {
        solver: Solver::new(Config::default()),
        clause: Vec::new(),
        assumptions: Vec::new(),
        status: None,
        variables: HashMap::new(),
        external_variables: Arc::new(RwLock::new(Vec::new())),
    }))
    .cast()
}

/// # Safety
/// The handle must be null or a live handle returned by `ipasir_init`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ipasir_release(ptr: *mut c_void) {
    if !ptr.is_null() {
        // SAFETY: the caller transfers ownership of the live handle exactly once.
        drop(unsafe { Box::from_raw(ptr.cast::<Context>()) });
    }
}

/// # Safety
/// The handle must be null or a live, exclusively accessed IPASIR handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ipasir_add(ptr: *mut c_void, lit: c_int) {
    // SAFETY: the handle contract is forwarded from this function's caller.
    let Some(ctx) = (unsafe { context(ptr) }) else { return };
    ctx.status = None;
    if lit == 0 {
        ctx.solver.add_clause(&ctx.clause);
        ctx.clause.clear();
    } else if let Some(lit) = Lit::from_dimacs(lit) {
        let dense = ctx.intern(lit);
        ctx.clause.push(dense);
    }
}

/// # Safety
/// The handle must be null or a live, exclusively accessed IPASIR handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ipasir_assume(ptr: *mut c_void, lit: c_int) {
    // SAFETY: the handle contract is forwarded from this function's caller.
    let Some(ctx) = (unsafe { context(ptr) }) else { return };
    if let Some(lit) = Lit::from_dimacs(lit) {
        let dense = ctx.intern(lit);
        ctx.assumptions.push(dense);
        ctx.status = None;
    }
}

/// # Safety
/// The handle must be null or a live, exclusively accessed IPASIR handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ipasir_solve(ptr: *mut c_void) -> c_int {
    // SAFETY: the handle contract is forwarded from this function's caller.
    let Some(ctx) = (unsafe { context(ptr) }) else { return 0 };
    if !ctx.clause.is_empty() {
        ctx.assumptions.clear();
        ctx.status = None;
        return 0;
    }
    let status = ctx.solver.solve_with_assumptions(&ctx.assumptions);
    ctx.assumptions.clear();
    ctx.status = Some(status);
    match status {
        Status::Sat => 10,
        Status::Unsat => 20,
        Status::Unknown => 0,
    }
}

/// # Safety
/// The handle must be null or a live, exclusively accessed IPASIR handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ipasir_val(ptr: *mut c_void, lit: c_int) -> c_int {
    // SAFETY: the handle contract is forwarded from this function's caller.
    let Some(ctx) = (unsafe { context(ptr) }) else { return 0 };
    let Some(literal) = Lit::from_dimacs(lit) else { return 0 };
    if ctx.status != Some(Status::Sat) {
        return 0;
    }
    let Some(literal) = ctx.lookup(literal) else { return 0 };
    match ctx.solver.model_value(literal) {
        Some(true) => lit,
        Some(false) => -lit,
        None => 0,
    }
}

/// # Safety
/// The handle must be null or a live, exclusively accessed IPASIR handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ipasir_failed(ptr: *mut c_void, lit: c_int) -> c_int {
    // SAFETY: the handle contract is forwarded from this function's caller.
    let Some(ctx) = (unsafe { context(ptr) }) else { return 0 };
    let Some(literal) = Lit::from_dimacs(lit) else { return 0 };
    let Some(literal) = ctx.lookup(literal) else { return 0 };
    i32::from(ctx.status == Some(Status::Unsat) && ctx.solver.failed_assumptions().contains(&literal))
}

/// # Safety
/// The handle and callback state must remain valid for every callback invocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ipasir_set_terminate(
    ptr: *mut c_void,
    state: *mut c_void,
    callback: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
) {
    // SAFETY: the handle contract is forwarded from this function's caller.
    let Some(ctx) = (unsafe { context(ptr) }) else { return };
    let state = state as usize;
    ctx.solver.set_terminate_callback(callback.map(|callback| {
        Arc::new(move || {
            // SAFETY: the caller guarantees the callback and state remain valid.
            unsafe { callback(state as *mut c_void) != 0 }
        }) as Arc<dyn Fn() -> bool + Send + Sync>
    }));
}

/// # Safety
/// The handle and callback state must remain valid for every callback invocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ipasir_set_learn(
    ptr: *mut c_void,
    state: *mut c_void,
    max_length: c_int,
    callback: Option<unsafe extern "C" fn(*mut c_void, *mut c_int)>,
) {
    // SAFETY: the handle contract is forwarded from this function's caller.
    let Some(ctx) = (unsafe { context(ptr) }) else { return };
    let state = state as usize;
    let external_variables = ctx.external_variables.clone();
    ctx.solver.set_learn_callback(callback.map(|callback| {
        let export = move |clause: &[Lit]| {
            let external = external_variables.read().unwrap();
            let mut clause: Vec<c_int> = clause
                .iter()
                .map(|lit| {
                    let number = external[lit.var().index()] as i32;
                    if lit.is_negative() { -number } else { number }
                })
                .collect();
            clause.push(0);
            // SAFETY: the callback and state are valid; the terminated buffer lives through the call.
            unsafe { callback(state as *mut c_void, clause.as_mut_ptr()) };
        };
        (max_length.max(0) as usize, Arc::new(export) as Arc<dyn Fn(&[Lit]) + Send + Sync>)
    }));
}
