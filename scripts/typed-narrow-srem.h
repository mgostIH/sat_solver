// Supplemental experiment on pinned Bitwuzla; no rule for signed division.
#include <cstdio>
#include <cstdlib>
#include <string_view>
#include <unordered_map>
#include <vector>

#include "node/node_manager.h"
#include "node/node_utils.h"
#include "preprocess/assertion_vector.h"
#include "util/printer.h"

namespace bzla::preprocess {
namespace {
void narrow_srem(NodeManager& nm, AssertionVector& assertions) {
    using node::Kind;
    struct Visit { Node term; bool expanded; };
    const bool audit = std::getenv("TYPED_WIDTH_AUDIT") != nullptr;
    std::vector<Visit> pending;
    std::unordered_map<Node, Node> mapped;
    size_t applications = 0;
    for (size_t i = 0; i < assertions.size(); ++i) {
        Node root = assertions[i];
        if (root.node_info().lambda || root.node_info().quantifier) continue;
        pending.push_back({root, false});
        while (!pending.empty()) {
            Visit work = std::move(pending.back());
            pending.pop_back();
            const Node& n = work.term;
            if (mapped.contains(n)) continue;
            if (n.num_children() && !work.expanded) {
                pending.push_back({n, true});
                for (const Node& c : n) {
                    if (!mapped.contains(c)) pending.push_back({c, false});
                }
                continue;
            }
            Node result;
            if (n.kind() == Kind::BV_SREM && n[0].kind() == Kind::BV_SIGN_EXTEND
                && n[1].kind() == Kind::BV_SIGN_EXTEND && n[0].index(0) != 0
                && n[0].index(0) == n[1].index(0) && n[0][0].type() == n[1][0].type()) {
                // Divisor zero returns the dividend; otherwise the signed remainder always fits the input width.
                Node r = nm.mk_node(Kind::BV_SREM, {mapped.at(n[0][0]), mapped.at(n[1][0])});
                result = nm.mk_node(Kind::BV_SIGN_EXTEND, {r}, n[0].indices());
                if (audit) {
                    const auto equivalence = nm.mk_node(Kind::EQUAL, {n, result});
                    std::cerr << "typed-width-equivalence " << util::set_letify(false) << equivalence << '\n';
                }
                ++applications;
            } else {
                result = n;
                for (const Node& c : n) {
                    if (mapped.at(c) != c) {
                        result = node::utils::rebuild_node(nm, n, mapped);
                        break;
                    }
                }
            }
            mapped.emplace(n, std::move(result));
        }
        const Node& result = mapped.at(root);
        if (result != root) assertions.replace(i, result);
    }
    std::fprintf(stderr, "typed-width applications=%zu\n", applications);
}
} // namespace
} // namespace bzla::preprocess
