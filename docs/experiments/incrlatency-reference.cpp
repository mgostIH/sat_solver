#include "cadical.hpp"
#include <chrono>
#include <cstdio>
#include <fstream>
#include <sstream>
#include <string>

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    std::ifstream in(argv[1]);
    if (!in) return 2;
    CaDiCaL::Solver solver;
    std::string line;
    bool assume = false;
    int query = 0;
    while (std::getline(in, line)) {
        if (line.empty() || line[0] == 'c' || line[0] == 'p') continue;
        std::istringstream tokens(line);
        std::string token;
        while (tokens >> token) {
            if (token == "a") { assume = true; continue; }
            int lit = std::stoi(token);
            if (assume && !lit) {
                auto start = std::chrono::steady_clock::now();
                int status = solver.solve();
                auto ns = std::chrono::duration_cast<std::chrono::nanoseconds>(std::chrono::steady_clock::now() - start).count();
                std::printf("%d %d %.9f %lld %lld %lld %lld", ++query, status, ns * 1e-9,
                    (long long)solver.get_statistic_value("conflicts"),
                    (long long)solver.get_statistic_value("decisions"),
                    (long long)solver.get_statistic_value("propagations"),
                    (long long)solver.get_statistic_value("restarts"));
#ifdef EXTRA_COUNTERS
                for (auto name : {"reductions", "vivifications", "eliminations", "probingrounds", "stable_phases_total"})
                    std::printf(" %lld", (long long)solver.get_statistic_value(name));
#endif
                std::puts("");
                assume = false;
            } else if (assume) solver.assume(lit);
            else solver.add(lit);
        }
    }
}
