#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <expected>
#include <functional>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include "core/core_status.h"
#include "crypto/crypto.h"
#include "crypto/secure_allocator.h"
#include "crypto/secure_buffer.h"
#include "db/db.h"
#include "types/account_binary.h"
#include "types/account_fields.h"
#include "types/account_index.h"
#include "types/account_size.h"
#include "types/vault_meta.h"

// Plaintext of an account, as exchanged with callers of Core: a
// description, shown in account lists and searched, plus any number of
// fields (see AccountFields). The description is a fixed-capacity,
// NUL-padded buffer, as in AccountEntry. Move-only, like the secrets it
// holds.
struct AccountPlain {
  // Revision the account was read at (set by Core::GetAccount; ignored by
  // AddAccount). Pass it back to EditAccount to detect concurrent edits.
  std::int64_t revision = 0;
  std::array<char, AccountSize::kDescription> description{};
  AccountFields fields;

  AccountPlain() noexcept = default;
  AccountPlain(const AccountPlain&) = delete;
  AccountPlain& operator=(const AccountPlain&) = delete;
  AccountPlain(AccountPlain&&) noexcept = default;
  AccountPlain& operator=(AccountPlain&&) noexcept = default;

  // Wipes the description and every field.
  void SetZero() noexcept;
  ~AccountPlain() noexcept;
};

// Plaintext view of a single index entry: the account's storage position
// plus its decrypted description, used to render account lists without
// decrypting the (much larger) account data.
struct AccountEntry {
  // Stable identifier used to address the account in every Core operation.
  std::int64_t id = -1;
  // Place of the account in the list (0-based).
  std::int64_t position = -1;
  // Current revision of the account (see AccountPlain::revision).
  std::int64_t revision = 0;
  std::array<char, AccountSize::kDescription> description{};

  void SetZero() noexcept;
  ~AccountEntry() noexcept;
};

// The decrypted account list, kept in guarded memory (see SecureAllocator).
using AccountEntryList =
    std::vector<AccountEntry, SecureAllocator<AccountEntry>>;

// Copies `value` into `field`, NUL-padding the remainder. Returns false
// without modifying `field` if `value` does not fit.
bool SetAccountField(std::span<char> field, std::string_view value) noexcept;

// Returns a view of `field` up to its first NUL byte (or the whole field if
// it is not NUL-terminated).
std::string_view GetAccountField(std::span<const char> field) noexcept;

// Core is the single entry point for every action the password manager can
// perform on a vault: unlocking it, and adding, editing, removing and
// reordering the accounts it stores, plus reading them back.
//
// A Core instance may hold the full account index (position + description)
// in memory at once, but only ever decrypts one full account at a time; any
// operation that can invalidate the loaded index or the loaded account
// clears the corresponding cache instead of leaving stale plaintext around.
//
// Core is not thread-safe: callers must serialize access to a single
// instance themselves.
class Core {
 public:
  Core() noexcept;
  ~Core();

  Core(const Core&) = delete;
  Core& operator=(const Core&) = delete;
  Core(Core&&) = delete;
  Core& operator=(Core&&) = delete;

  // Creates a new vault at `db_path` protected by `master_password` and
  // leaves it unlocked. A random salt is generated and the master key is
  // derived from the password with Argon2id using `kdf_params`, which are
  // stored in the vault. Replaces any previously open vault.
  //
  // kAlreadyExists if `db_path` already holds a vault (or accounts);
  // kInvalidArgument if the password is empty or `kdf_params` are not
  // Crypto::IsValidKdfParams (e.g. above Crypto::kMaxKdfParams).
  CoreStatus Create(
      std::string_view db_path, std::string_view master_password,
      const Crypto::KdfParams& kdf_params = Crypto::kDefaultKdfParams);
  // Unlocks the existing vault at `db_path` with `master_password`.
  // Replaces any previously open vault.
  //
  // kNotFound if there is no vault at `db_path`; kWrongPassword if the
  // password does not open it; kUnsupportedVersion if a newer version of the
  // program wrote it; kCorrupted if its metadata is unusable, including KDF
  // parameters out of range (checked before deriving anything).
  CoreStatus Unlock(std::string_view db_path, std::string_view master_password);
  // Replaces the master password of the open vault. `current_password` must
  // open the vault. Every account is re-encrypted under a key derived from
  // `new_password` with a fresh salt, using `kdf_params` (or the vault's
  // current parameters if not given), and the key epoch is bumped; all of it
  // in one transaction, so on any failure the vault is left exactly as it
  // was and the session keeps the old key.
  //
  // kWrongPassword if `current_password` is wrong; kInvalidArgument if
  // `new_password` is empty or `kdf_params` are invalid; kCorrupted if some
  // account cannot be decrypted (nothing is changed then either).
  CoreStatus ChangeMasterPassword(
      std::string_view current_password, std::string_view new_password,
      const std::optional<Crypto::KdfParams>& kdf_params = std::nullopt);
  // Closes the vault, wipes the master key and every cached plaintext, and
  // forgets which vault was open.
  void Close() noexcept;
  [[nodiscard]] bool IsOpen() const noexcept;

  // Locks the session: wipes the master key and every cached plaintext and
  // closes the vault like Close(), but remembers which vault it was, so
  // UnlockLocked() only needs the master password (e.g. after a period of
  // inactivity). A no-op if no vault was opened.
  void Lock() noexcept;
  // Whether the session is locked: it remembers a vault but holds no key.
  [[nodiscard]] bool IsLocked() const noexcept;
  // Unlocks the vault the session was locked on (see Unlock). If it fails,
  // the session stays locked on the same vault. kNotFound if the session
  // remembers no vault (never opened, or closed with Close()).
  CoreStatus UnlockLocked(std::string_view master_password);

  // Every operation below returns kLocked if no vault is open. They also
  // return kLocked, and lock the session (see Lock), if another program
  // changed the master password since this session unlocked the vault:
  // unlock it again with the new password (UnlockLocked). Writes check this
  // before writing anything.
  //
  // Accounts are addressed by their id (AccountEntry::id), which never
  // changes and is never reused, so an id read from the index keeps naming
  // the same account even if another program removes or reorders accounts
  // in the meantime: at worst the operation reports kNotFound.

  // Encrypts and appends `account` as a new entry and writes its id to
  // *out_id if given. Invalidates the cached index.
  CoreStatus AddAccount(const AccountPlain& account,
                        std::int64_t* out_id = nullptr);
  // Passed as `expected_revision` to EditAccount to overwrite the account
  // whatever its revision.
  static constexpr std::int64_t kAnyRevision = DB::kAnyRevision;

  // Encrypts and overwrites the account `id` (kNotFound if there is none),
  // provided nobody changed it since it was read at `expected_revision`
  // (normally the `revision` GetAccount returned): otherwise nothing is
  // written and kConflict is returned, so the caller can reload it and show
  // the newer version instead of silently discarding it. Invalidates the
  // cached index, and clears the loaded account if it was `id`.
  CoreStatus EditAccount(std::int64_t id, std::int64_t expected_revision,
                         const AccountPlain& account);
  // Deletes the account `id`, shifting later positions down. Invalidates the
  // cached index and the loaded account.
  CoreStatus RemoveAccount(std::int64_t id);
  // Moves the account `id` to `to_position` (0-based), shifting the accounts
  // in between. Invalidates the cached index and the loaded account.
  CoreStatus ReorderAccount(std::int64_t id, std::int64_t to_position);

  // Reloads and decrypts every index entry from the vault into the cache
  // returned by Index(). Entries that fail authentication are left out.
  CoreStatus LoadIndex();
  // The index as loaded by the last LoadIndex() call. The reference stays
  // valid for the lifetime of the Core; its contents are replaced by the
  // next LoadIndex() and cleared by ClearIndex() and by any mutation.
  [[nodiscard]] const AccountEntryList& Index() const noexcept;
  void ClearIndex() noexcept;
  // Positions within Index() (0-based, ascending) of the entries whose
  // description contains `query`, ignoring ASCII case. An empty query
  // matches every entry. Works on the loaded index; call LoadIndex() first.
  [[nodiscard]] std::vector<std::size_t> SearchIndex(
      std::string_view query) const;

  // Whether another program committed a change to the vault since it was
  // unlocked, since the last LoadIndex() or since the last call to this
  // function, whichever was latest. When it did, the cached index and the
  // loaded account are cleared (they may be stale), so the caller should
  // LoadIndex() again. Changes made through this Core are not reported.
  // Cheap enough to poll (e.g. when a window regains focus).
  std::expected<bool, CoreStatus> CheckExternalChanges();

  // Number of accounts in the vault (without decrypting anything).
  std::expected<std::size_t, CoreStatus> Count();
  // Rebuilds the vault file to reclaim the space of deleted accounts.
  CoreStatus Compact();

  // Writes every account of the vault, in list order, to a new file at
  // `path` in the program's own export format: one AES-256-GCM ciphertext
  // under the master key, so the file opens with the vault's current
  // master password (and keeps opening with it after the password is
  // changed). The file is written next to `path` and then renamed into
  // place, so a failure never leaves a partial file at `path`.
  //
  // kAlreadyExists if `path` already exists; kError if it cannot be
  // written (or the vault is too large for the format, over 256 MiB).
  CoreStatus ExportVault(std::string_view path);
  // Adds every account of the exported vault at `path` to the end of this
  // vault, in their exported order, re-encrypted under this vault's key.
  // `password` is the master password the exported vault had when it was
  // exported, which may differ from this vault's. All the accounts are
  // added in one transaction: on any failure none is. Accounts already in
  // this vault are not detected, so importing the same file twice adds its
  // accounts twice. Writes the number of accounts added to *out_count if
  // given.
  //
  // kNotFound if there is no file at `path`; kWrongPassword if `password`
  // does not open it, or it was altered; kUnsupportedVersion if a newer
  // version of the program exported it; kCorrupted if it is not an export
  // or is malformed.
  CoreStatus ImportVault(std::string_view path, std::string_view password,
                         std::size_t* out_count = nullptr);

  // Decrypts the account `id`, replacing whatever account was
  // previously loaded, and returns a pointer to it. The pointer is
  // invalidated by the next call to GetAccount or ClearAccount, or by any
  // mutating operation. kCorrupted if the stored data fails authentication.
  std::expected<const AccountPlain*, CoreStatus> GetAccount(std::int64_t id);
  [[nodiscard]] const AccountPlain* CurrentAccount() const noexcept;
  void ClearAccount() noexcept;

 private:
  using KeyView = std::span<const std::byte, Crypto::Size::kKey>;
  using MutableKeyView = std::span<std::byte, Crypto::Size::kKey>;

  DB db_;
  // Crypto::Size::kKey bytes while a vault is open, empty otherwise. Lives
  // in guarded memory, like every key derived on the way to it, and is kept
  // inaccessible (SecureAccess::kNone) except while an operation reads it
  // through a KeyReader. The index and the loaded account stay readable:
  // callers read them at any time through Index() and CurrentAccount().
  SecureBuffer master_key_;
  std::int64_t key_epoch_ = 0;
  // Path of the vault opened by the last successful Create or Unlock; kept
  // by Lock() and forgotten by Close().
  std::string db_path_;
  // DB::DataVersion() as of the last unlock, LoadIndex or
  // CheckExternalChanges.
  std::int64_t data_version_ = 0;

  // Upgrades the open vault, whose metadata is `meta` and whose key is
  // `key`, from meta.version to VaultMeta::kCurrentVersion, in one
  // transaction: on failure nothing changes. Updates meta.version.
  CoreStatus MigrateVault(VaultMeta& meta, KeyView key);
  // One migration step: upgrades the vault by exactly one version, inside
  // MigrateVault's transaction.
  using MigrationStep = CoreStatus (Core::*)(KeyView key);

  // Makes `key` the master key and locks it away until it is read.
  void AdoptKey(SecureBuffer key) noexcept;
  // Makes the master key readable for the lifetime of the object. Check
  // Ok() before reading it.
  class KeyReader {
   public:
    explicit KeyReader(Core& core) noexcept
        : access_(core.master_key_, Crypto::SecureAccess::kReadOnly) {
    }
    [[nodiscard]] bool Ok() const noexcept {
      return access_.Ok();
    }

   private:
    SecureBuffer::ScopedAccess access_;
  };

  // Records the current DB::DataVersion() in data_version_.
  void SnapshotDataVersion();
  // Runs `write` in one transaction after checking that the vault's key
  // epoch is still the one this session unlocked with. If another program
  // changed the master password meanwhile, nothing is written, the session
  // is locked and kLocked is returned.
  CoreStatus WriteWithCurrentKey(const std::function<CoreStatus()>& write);
  // Locks the session and returns true if the vault's key epoch changed
  // since it was unlocked (i.e. our key no longer opens it).
  bool KeyIsStale();

  AccountEntryList index_;
  SecureUniquePtr<AccountPlain> loaded_account_;
  std::int64_t loaded_id_ = -1;

  // A zeroed, guarded buffer sized for a key.
  static SecureBuffer NewKey();
  // The whole of `key`, which must hold Crypto::Size::kKey bytes.
  static KeyView View(const SecureBuffer& key) noexcept;
  static MutableKeyView View(SecureBuffer& key) noexcept;

  // Derives the key for `meta` from `password` into `key`.
  static bool DeriveKey(std::string_view password, const VaultMeta& meta,
                        MutableKeyView key);
  // Fills meta.verifier* by encrypting the known verifier block with `key`.
  static bool SealVerifier(KeyView key, VaultMeta& meta);
  // True if `key` decrypts and authenticates meta.verifier.
  static bool CheckVerifier(KeyView key, const VaultMeta& meta);

  // Encrypts `account` with `key` into `out` under `uid` (the account's
  // stable random identifier, generated once by AddAccount).
  static bool Encode(KeyView key, const AccountPlain& account,
                     const std::array<std::byte, AccountSize::kUid>& uid,
                     AccountBinary& out);
  // Decrypts `binary` in place with `key` and copies it into `out`.
  static bool Decode(KeyView key, AccountBinary& binary, AccountPlain& out);
  // Decrypts the description of `index` into `out`. `index` is left as it
  // was: the plaintext only ever exists in `out`.
  bool DecodeDescription(const AccountIndex& index, AccountEntry& out) const;
};
