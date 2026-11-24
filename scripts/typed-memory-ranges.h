// Study adapter for pinned Bitwuzla 0.11.0; included only by the experimental build.
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <vector>

#include "node/node_manager.h"
#include "preprocess/assertion_vector.h"

namespace bzla::preprocess {
namespace {
struct Cell {
    uint64_t address;
    Node value;
};
struct Range {
    uint64_t lo, hi;
    Node value;
};

void add_memory_ranges(NodeManager& nm, AssertionVector& assertions) {
    using node::Kind;
    const size_t roots = assertions.size();
    constexpr size_t min_run = 8, max_ranges = 8, max_lemmas = 4096;
    std::fputs("typed-memory begin\n", stderr);
    if (roots < min_run) {
        std::fputs("typed-memory reads=0 implications=0\n", stderr);
        return;
    }

    std::unordered_map<Node, std::vector<Cell>> cells;
    for (size_t i = 0; i < roots; ++i) {
        const Node& eq = assertions[i];
        if (eq.kind() != Kind::EQUAL) continue;
        const unsigned side = eq[0].kind() == Kind::SELECT ? 0 : 1;
        const Node& read = eq[side];
        const Node& value = eq[1 - side];
        if (read.kind() != Kind::SELECT || !read[0].is_const() || !read[1].is_value()
            || !read[1].type().is_bv() || read[1].type().bv_size() > 64
            || !value.is_value() || !value.type().is_bv()) continue;
        cells[read[0]].push_back({read[1].value<BitVector>().to_uint64(), value});
    }
    std::unordered_map<Node, std::vector<Range>> ranges;
    for (auto& [array, v] : cells) {
        if (v.size() < min_run) continue;
        std::sort(v.begin(), v.end(), [](const Cell& a, const Cell& b) { return a.address < b.address; });
        std::vector<Range> result;
        Range current{v.front().address, v.front().address, v.front().value};
        bool consistent = true;
        auto finish = [&] {
            if (current.hi - current.lo >= min_run - 1) result.push_back(current);
        };
        for (size_t i = 1; i < v.size(); ++i) {
            const auto& cell = v[i];
            if (cell.address == current.hi) {
                if (cell.value != current.value) {
                    consistent = false;
                    break;
                }
            } else if (cell.address - current.hi == 1 && cell.value == current.value) {
                current.hi = cell.address;
            } else {
                finish();
                current = {cell.address, cell.address, cell.value};
            }
        }
        if (!consistent) continue;
        finish();
        if (result.empty()) continue;
        if (result.size() > max_ranges) {
            std::partial_sort(result.begin(), result.begin() + max_ranges, result.end(), [](const Range& a, const Range& b) {
                const auto as = a.hi - a.lo, bs = b.hi - b.lo;
                return as == bs ? a.lo < b.lo : as > bs;
            });
            result.resize(max_ranges);
        }
        ranges.emplace(array, std::move(result));
    }
    if (ranges.empty()) {
        std::fputs("typed-memory reads=0 implications=0\n", stderr);
        return;
    }

    std::unordered_set<uint64_t> seen;
    std::vector<Node> pending;
    size_t used_reads = 0, emitted = 0;
    for (size_t i = 0; i < roots && emitted < max_lemmas; ++i) {
        const Node& root = assertions[i];
        if (root.node_info().quantifier || root.node_info().lambda) continue;
        pending.push_back(root);
        while (!pending.empty() && emitted < max_lemmas) {
            Node cur = std::move(pending.back());
            pending.pop_back();
            if (!seen.insert(cur.id()).second) continue;
            pending.insert(pending.end(), cur.begin(), cur.end());
            if (cur.kind() != Kind::SELECT || cur[1].is_value()) continue;
            auto it = ranges.find(cur[0]);
            if (it == ranges.end()) continue;
            ++used_reads;
            const Node& idx = cur[1];
            const auto width = idx.type().bv_size();
            for (const auto& r : it->second) {
                // The original cell equalities stay active; the range condition is unsigned and nonwrapping.
                Node lo = nm.mk_value(BitVector::from_ui(width, r.lo));
                Node hi = nm.mk_value(BitVector::from_ui(width, r.hi));
                Node inside = nm.mk_node(Kind::AND, {nm.mk_node(Kind::BV_ULE, {lo, idx}),
                                                    nm.mk_node(Kind::BV_ULE, {idx, hi})});
                Node equality = nm.mk_node(Kind::EQUAL, {cur, r.value});
                assertions.push_back(nm.mk_node(Kind::IMPLIES, {inside, equality}), Node());
                if (++emitted == max_lemmas) break;
            }
        }
    }
    std::fprintf(stderr, "typed-memory reads=%zu implications=%zu\n", used_reads, emitted);
}
} // namespace
} // namespace bzla::preprocess
