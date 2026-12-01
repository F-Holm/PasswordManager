#pragma once

#include <array>
#include <cstddef>
#include <cstdint>

#include "crypto/crypto.h"
#include "crypto/secure_buffer.h"
#include "types/account_size.h"

struct AccountBinary {
  // Bumped by the database on every update (not encrypted, not secret); lets
  // an edit detect that someone else changed the account since it was read.
  std::int64_t revision = 0;
  std::array<std::byte, AccountSize::kUid> uid;
  std::array<std::byte, AccountSize::kDescription> description;
  // Encrypted account data. Its length is not fixed, so it lives on the
  // heap and AccountBinary is move-only.
  SecureBuffer data;
  std::array<std::byte, Crypto::Size::kIv> iv_description;
  std::array<std::byte, Crypto::Size::kIv> iv_data;
  std::array<std::byte, Crypto::Size::kTag> tag_description;
  std::array<std::byte, Crypto::Size::kTag> tag_data;

  AccountBinary() noexcept = default;
  AccountBinary(const AccountBinary&) = delete;
  AccountBinary& operator=(const AccountBinary&) = delete;
  AccountBinary(AccountBinary&&) noexcept = default;
  AccountBinary& operator=(AccountBinary&&) noexcept = default;

  // Wipes every field and releases `data`.
  void SetZero() noexcept;
  ~AccountBinary() noexcept;
};
