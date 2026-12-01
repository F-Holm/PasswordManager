#pragma once

#include <cstddef>

namespace AccountSize {
static constexpr std::size_t kDescription = 128;
static constexpr std::size_t kEmail = 256;
static constexpr std::size_t kUsername = 128;
static constexpr std::size_t kPassword = 256;
static constexpr std::size_t kExtra = 1024;
static constexpr std::size_t kData = kEmail + kUsername + kPassword + kExtra;
// Account fields (see types/account_fields.h): every name takes exactly
// kFieldName bytes, values are variable-length up to kMaxFieldValue.
static constexpr std::size_t kFieldName = 64;
static constexpr std::size_t kMaxFieldValue = std::size_t{64} << 10;  // 64 KiB
// Serialized account data is zero-padded to at least kMinData bytes, and
// above that to the next power of two, so its size says nothing about how
// many fields an account has. kMaxData is the largest it can get; anything
// bigger is rejected as corrupt before it is copied out of the database.
static constexpr std::size_t kMinData = std::size_t{4} << 10;  // 4 KiB
static constexpr std::size_t kMaxData = std::size_t{1} << 20;  // 1 MiB
// Random per-account identifier, bound into the ciphertexts via AAD.
static constexpr std::size_t kUid = 16;
}  // namespace AccountSize
