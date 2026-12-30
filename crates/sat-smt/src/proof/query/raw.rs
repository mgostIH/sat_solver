//! Import external syntax without passing through any simplifying `Terms` constructor.

use super::{Input, ProofOrigin, ProofQuery};
use crate::proof::{
    Declaration, DeclarationId, OriginExpr, OriginExprId, OriginOp, ProofError, ProofLimit, ProofProfile, QueryWork,
    RootFrame,
};
use crate::term::FxMap;
use crate::{BvVal, Kind, MAX_WIDTH, Sort};

/// Query-local variable. `id` must be unique; a name is never a binding key.
#[derive(Clone, Debug)]
pub struct RawDeclaration {
    pub id: u32,
    pub name: Option<Box<str>>,
    pub sort: Sort,
}

#[derive(Clone, Debug)]
pub enum RawOp {
    /// A [`RawDeclaration::id`], not a position in the node table.
    Variable(u32),
    Constant(BvVal),
    /// Canonical Bool/BV/array operations only. Arena handles, including
    /// `Kind::Var` and `Kind::Const`, are not external operators.
    Builtin(Kind),
}

/// Node ID is its zero-based position. Operands must precede the node.
#[derive(Clone, Debug)]
pub struct RawNode {
    pub sort: Sort,
    pub op: RawOp,
    pub args: Box<[u32]>,
}

fn valid_sort(sort: Sort) -> bool {
    matches!(
        sort,
        Sort::Bool | Sort::BitVec(1..=MAX_WIDTH) | Sort::Array { index: 1..=MAX_WIDTH, value: 1..=MAX_WIDTH }
    )
}

fn validate(
    id: u32,
    node: &RawNode,
    nodes: &[RawNode],
    declarations: &FxMap<u32, (DeclarationId, Sort)>,
) -> Result<(), ProofError> {
    let sort = node.sort;
    let args = &node.args;
    if !valid_sort(sort) || args.iter().any(|&child| child >= id) {
        return Err(ProofError::InvalidRawNode(id));
    }
    let arg = |i: usize| nodes[args[i] as usize].sort;
    let binary = || args.len() == 2 && arg(0) == arg(1);
    let valid = match &node.op {
        RawOp::Variable(key) => args.is_empty() && declarations.get(key).is_some_and(|&(_, s)| s == sort),
        RawOp::Constant(value) => args.is_empty() && sort == Sort::BitVec(value.width()),
        RawOp::Builtin(kind) => match *kind {
            Kind::Bool(_) => args.is_empty() && sort.is_bool(),
            Kind::Not => args.len() == 1 && sort.is_bool() && arg(0) == sort,
            Kind::And | Kind::Or => {
                args.len() >= 2 && sort.is_bool() && args.iter().all(|&a| nodes[a as usize].sort.is_bool())
            }
            Kind::Xor => binary() && sort.is_bool() && arg(0) == sort,
            Kind::Ite => args.len() == 3 && arg(0).is_bool() && arg(1) == sort && arg(2) == sort,
            Kind::Eq => binary() && sort.is_bool(),
            Kind::BvNot | Kind::BvNeg => args.len() == 1 && sort.is_bv() && arg(0) == sort,
            Kind::BvAnd
            | Kind::BvOr
            | Kind::BvXor
            | Kind::BvAdd
            | Kind::BvSub
            | Kind::BvMul
            | Kind::BvShl
            | Kind::BvLshr
            | Kind::BvAshr => binary() && sort.is_bv() && arg(0) == sort,
            Kind::BvUlt | Kind::BvSlt => binary() && arg(0).is_bv() && sort.is_bool(),
            Kind::Concat => {
                args.len() == 2
                    && arg(0).is_bv()
                    && arg(1).is_bv()
                    && sort == Sort::BitVec(arg(0).width() + arg(1).width())
            }
            Kind::Extract { hi, lo } => {
                args.len() == 1
                    && arg(0).is_bv()
                    && lo <= hi
                    && hi < arg(0).width()
                    && sort == Sort::BitVec(hi - lo + 1)
            }
            Kind::SignExt(extra) => {
                args.len() == 1
                    && arg(0).is_bv()
                    && sort.is_bv()
                    && arg(0).width().checked_add(extra) == Some(sort.width())
            }
            Kind::ConstArray => {
                args.len() == 1 && matches!(sort, Sort::Array { value, .. } if arg(0) == Sort::BitVec(value))
            }
            Kind::Select => {
                args.len() == 2
                    && matches!(arg(0), Sort::Array { index, value }
                if arg(1) == Sort::BitVec(index) && sort == Sort::BitVec(value))
            }
            Kind::Store => {
                args.len() == 3
                    && arg(0) == sort
                    && matches!(sort, Sort::Array { index, value }
                if arg(1) == Sort::BitVec(index) && arg(2) == Sort::BitVec(value))
            }
            _ => return Err(ProofError::UnsupportedRawOperator { node: id, kind: *kind }),
        },
    };
    valid.then_some(()).ok_or(ProofError::InvalidRawNode(id))
}

impl ProofQuery {
    /// Validate the complete supplied table, then record reachable syntax in
    /// canonical left-to-right DFS postorder. No interning, rewriting or solver
    /// state. Root lists contain node positions, including repeated positions.
    /// Only assertions and assumptions must be Boolean; outputs are not units.
    pub fn from_raw(
        declarations: Vec<RawDeclaration>,
        nodes: Vec<RawNode>,
        assertions: &[u32],
        assumptions: &[u32],
        requested_outputs: &[u32],
        profile: ProofProfile,
    ) -> Result<Self, ProofError> {
        Self::from_raw_frame(
            declarations,
            nodes,
            RootFrame::Ordered(assertions),
            assumptions,
            requested_outputs,
            profile,
        )
    }

    /// Like [`Self::from_raw`], optionally removing a designated synthetic
    /// conjunction before traversal. Its node is still validated. The captured
    /// input records the resulting ordered roots, not the transport wrapper.
    pub fn from_raw_frame(
        declarations: Vec<RawDeclaration>,
        nodes: Vec<RawNode>,
        frame: RootFrame<'_>,
        assumptions: &[u32],
        requested_outputs: &[u32],
        profile: ProofProfile,
    ) -> Result<Self, ProofError> {
        if nodes.len() > profile.max_origin_nodes || nodes.len() > u32::MAX as usize {
            return Err(ProofError::BudgetExceeded(ProofLimit::OriginNodes));
        }
        let assertions = match frame {
            RootFrame::Ordered(roots) => roots,
            RootFrame::SyntheticAnd(id) => {
                let Some(RawNode { op: RawOp::Builtin(Kind::And), args, .. }) = nodes.get(id as usize) else {
                    return Err(ProofError::InvalidRawRoot(id));
                };
                args.as_ref()
            }
        };
        let mut work = QueryWork::default();
        work.reserve_origin::<Declaration>(declarations.len(), profile)?;
        work.reserve_origin::<OriginExpr>(nodes.len(), profile)?;
        work.reserve_origin::<u32>(nodes.len(), profile)?;
        for roots in [assertions, assumptions, requested_outputs] {
            work.reserve_origin::<OriginExprId>(roots.len(), profile)?;
        }
        let mut bindings = FxMap::default();
        let mut variables = Vec::with_capacity(declarations.len());
        for RawDeclaration { id, name, sort } in declarations {
            let binding = (DeclarationId(variables.len()), sort);
            if !valid_sort(sort) || bindings.insert(id, binding).is_some() {
                return Err(ProofError::InvalidRawDeclaration(id));
            }
            work.reserve_origin::<u8>(name.as_deref().map_or(0, str::len), profile)?;
            variables.push(Declaration::Variable { name, sort, occurrence: id });
        }
        for (i, node) in nodes.iter().enumerate() {
            work.reserve_origin::<OriginExprId>(node.args.len(), profile)?;
            if let RawOp::Constant(value) = &node.op {
                work.reserve_origin::<u64>(value.limbs().len(), profile)?;
            }
            validate(i as u32, node, &nodes, &bindings)?;
        }

        // One frame per path node, not per edge. A shared node is visited
        // once, but distinct nodes naming the same declaration stay distinct.
        let mut ids = vec![None; nodes.len()];
        let mut order = Vec::new();
        let mut stack = Vec::new();
        let mut roots = |roots: &[u32], boolean: bool| -> Result<_, ProofError> {
            let mut out = Vec::with_capacity(roots.len());
            for &root in roots {
                if nodes.get(root as usize).is_none_or(|n| boolean && !n.sort.is_bool()) {
                    return Err(ProofError::InvalidRawRoot(root));
                }
                stack.push((root, 0usize));
                while let Some(&mut (pos, ref mut next)) = stack.last_mut() {
                    if ids[pos as usize].is_some() {
                        stack.pop();
                    } else if let Some(&child) = nodes[pos as usize].args.get(*next) {
                        *next += 1;
                        stack.push((child, 0));
                    } else {
                        ids[pos as usize] = Some(OriginExprId(order.len() as u32));
                        order.push(pos);
                        stack.pop();
                    }
                }
                out.push(ids[root as usize].expect("visited root"));
            }
            Ok((out.into_boxed_slice(), order.len()))
        };
        let (assertions, _) = roots(assertions, true)?;
        let (assumptions, constraint_nodes) = roots(assumptions, true)?;
        let (requested_outputs, _) = roots(requested_outputs, false)?;
        let mut nodes: Vec<_> = nodes.into_iter().map(Some).collect();
        let mut expressions = Vec::with_capacity(order.len());
        for &pos in &order {
            let RawNode { sort, op, args } = nodes[pos as usize].take().expect("unique postorder position");
            let op = match op {
                RawOp::Variable(key) => OriginOp::Variable(bindings[&key].0),
                RawOp::Constant(value) => OriginOp::Constant(value),
                RawOp::Builtin(kind) => OriginOp::Builtin(kind),
            };
            let args = args.into_iter().map(|i| ids[i as usize].expect("visited operand")).collect();
            expressions.push(OriginExpr { sort, op, args });
        }
        let input = Input {
            origin: ProofOrigin::RawTerms,
            declarations: variables.into_boxed_slice(),
            expressions: expressions.into_boxed_slice(),
            raw_node_ids: order.into_boxed_slice(),
            scope_starts: Box::default(),
            assertions,
            assumptions,
            requested_outputs,
        };
        Ok(Self::new(input, profile, constraint_nodes))
    }
}
