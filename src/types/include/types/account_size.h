#pragma once

#include <cstddef>

namespace AccountSize {
static constexpr std::size_t kDescription = 128;
static constexpr std::size_t kEmail = 256;
static constexpr std::size_t kUsername = 128;
static constexpr std::size_t kPassword = 256;
static constexpr std::size_t kExtra = 1024;
static constexpr std::size_t kData = kEmail + kUsername + kPassword + kExtra;
// Largest account data blob the vault reads back; anything bigger is
// rejected as corrupt before it is copied out of the database.
static constexpr std::size_t kMaxData = std::size_t{1} << 20;  // 1 MiB
// Random per-account identifier, bound into the ciphertexts via AAD.
static constexpr std::size_t kUid = 16;
}  // namespace AccountSize
