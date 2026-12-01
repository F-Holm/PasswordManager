#pragma once

#include <cstddef>
#include <memory>
#include <span>

// Heap buffer for secrets whose size is only known at run time.
//
// The memory is reserved once, zero-initialized, and never grows: growing
// would copy the contents to a new block and leave the old one behind
// unwiped. It is wiped with Crypto::SecureClear whenever it is released (on
// Reset, on destruction and before being overwritten by a move), so no
// plaintext outlives the buffer. Move-only, so a secret is never silently
// duplicated; a moved-from buffer is empty.
class SecureBuffer {
 public:
  SecureBuffer() noexcept = default;
  // Allocates `size` zero bytes. Throws std::bad_alloc if memory runs out.
  explicit SecureBuffer(std::size_t size);
  ~SecureBuffer() noexcept;

  SecureBuffer(const SecureBuffer&) = delete;
  SecureBuffer& operator=(const SecureBuffer&) = delete;
  SecureBuffer(SecureBuffer&& other) noexcept;
  SecureBuffer& operator=(SecureBuffer&& other) noexcept;

  [[nodiscard]] std::span<std::byte> Bytes() noexcept;
  [[nodiscard]] std::span<const std::byte> Bytes() const noexcept;
  [[nodiscard]] std::size_t Size() const noexcept;
  [[nodiscard]] bool Empty() const noexcept;

  // Wipes and frees the buffer, leaving it empty.
  void Reset() noexcept;

 private:
  // A dynamically sized array is the point of this class.
  std::unique_ptr<std::byte[]> data_;  // NOLINT(modernize-avoid-c-arrays)
  std::size_t size_ = 0;
};
