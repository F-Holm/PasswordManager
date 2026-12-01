#include "db/statement.h"

#include <sqlite3.h>

#include <cstring>
#include <utility>

Statement::Statement(sqlite3* db, std::string_view sql) {
  sqlite3_prepare_v2(db, sql.data(), static_cast<int>(sql.size()), &stmt_,
                     nullptr);
}

Statement::~Statement() {
  sqlite3_finalize(stmt_);
}

bool Statement::IsValid() const noexcept {
  return stmt_ != nullptr;
}

void Statement::BindInt64(int index, std::int64_t value) {
  sqlite3_bind_int64(stmt_, index, value);
}

void Statement::BindBlobRaw(int index, const void* data, int size) {
  sqlite3_bind_blob(stmt_, index, data, size, SQLITE_STATIC);
}

void Statement::BindBlob(int index, std::span<const std::byte> value) {
  // Every blob the vault stores is far below SQLite's (int-sized) limit;
  // anything larger is bound as NULL so the write fails instead of being
  // truncated.
  if (!std::in_range<int>(value.size())) {
    BindBlobRaw(index, nullptr, 0);
    return;
  }
  BindBlobRaw(index, value.data(), static_cast<int>(value.size()));
}

int Statement::Step() {
  return sqlite3_step(stmt_);
}

std::int64_t Statement::ColumnInt64(int index) const {
  return sqlite3_column_int64(stmt_, index);
}

const void* Statement::ColumnBlobData(int index) const {
  return sqlite3_column_blob(stmt_, index);
}

int Statement::ColumnBytes(int index) const {
  return sqlite3_column_bytes(stmt_, index);
}

bool Statement::ColumnBlob(int index, SecureBuffer& out,
                           std::size_t max_size) const {
  const void* blob = ColumnBlobData(index);
  const int bytes = ColumnBytes(index);
  if (blob == nullptr || bytes <= 0 || std::cmp_greater(bytes, max_size)) {
    return false;
  }
  SecureBuffer buffer(static_cast<std::size_t>(bytes));
  std::memcpy(buffer.Bytes().data(), blob, buffer.Size());
  out = std::move(buffer);
  return true;
}
