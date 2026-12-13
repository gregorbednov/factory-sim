// Reads a binary STL from stdin and emits the intersecting zero-based facet pairs.
#include <CGAL/Exact_predicates_inexact_constructions_kernel.h>
#include <CGAL/IO/STL.h>
#include <CGAL/Polygon_mesh_processing/self_intersections.h>
#include <CGAL/version.h>
#include <algorithm>
#include <array>
#include <iostream>
#include <iterator>
#include <utility>
#include <vector>

int main() {
    using Point = CGAL::Exact_predicates_inexact_constructions_kernel::Point_3;
    std::vector<Point> points;
    std::vector<std::array<std::size_t, 3>> faces;
    if (!CGAL::IO::read_STL(std::cin, points, faces) || faces.empty()) {
        std::cerr << "Could not read STL faces\n";
        return 1;
    }
    std::vector<std::pair<std::size_t, std::size_t>> pairs;
    CGAL::Polygon_mesh_processing::triangle_soup_self_intersections(
        points, faces, std::back_inserter(pairs));
    for (auto& [a, b] : pairs) {
        if (a > b) std::swap(a, b);
    }
    std::sort(pairs.begin(), pairs.end());
    std::cout << "{\"cgal_version\":\"" << CGAL_VERSION_STR
              << "\",\"triangles\":" << faces.size() << ",\"facet_pairs\":[";
    for (std::size_t i = 0; i < pairs.size(); ++i) {
        if (i) std::cout << ',';
        std::cout << '[' << pairs[i].first << ',' << pairs[i].second << ']';
    }
    std::cout << "]}\n";
}
