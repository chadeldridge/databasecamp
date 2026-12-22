//! Line-by-line LCS diff for reviewing `approvals.toml` changes.

/// Maximum lines per input before falling back to a whole-file replacement diff.
const MAX_LCS_LINES: usize = 5000;

/// One line in a review diff.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DiffLine {
    /// Line unchanged between old and new text.
    Same(String),
    /// Line present only in the new text.
    Added(String),
    /// Line present only in the old text.
    Removed(String),
}

/// Computes a line diff from `old` to `new` using longest common subsequence.
///
/// If either input exceeds 5 000 lines, emits all old lines as
/// [`DiffLine::Removed`] followed by all new lines as [`DiffLine::Added`].
#[must_use]
pub fn line_diff(old: &str, new: &str) -> Vec<DiffLine> {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();

    if old_lines.len() > MAX_LCS_LINES || new_lines.len() > MAX_LCS_LINES {
        let mut out = Vec::with_capacity(old_lines.len() + new_lines.len());
        out.extend(
            old_lines
                .into_iter()
                .map(|l| DiffLine::Removed(l.to_owned())),
        );
        out.extend(new_lines.into_iter().map(|l| DiffLine::Added(l.to_owned())));
        return out;
    }

    let pre = old_lines
        .iter()
        .zip(&new_lines)
        .take_while(|(a, b)| a == b)
        .count();
    let rem = old_lines.len().min(new_lines.len()) - pre;
    let suf = old_lines[pre..]
        .iter()
        .rev()
        .zip(new_lines[pre..].iter().rev())
        .take(rem)
        .take_while(|(a, b)| a == b)
        .count();
    let mut out = old_lines[..pre]
        .iter()
        .map(|&l| DiffLine::Same(l.to_owned()))
        .collect();
    lcs_middle(
        &old_lines[pre..old_lines.len() - suf],
        &new_lines[pre..new_lines.len() - suf],
        &mut out,
    );
    out.extend(
        old_lines[old_lines.len() - suf..]
            .iter()
            .map(|&l| DiffLine::Same(l.to_owned())),
    );
    out
}

fn lcs_middle(old: &[&str], new: &[&str], out: &mut Vec<DiffLine>) {
    let (m, n) = (old.len(), new.len());
    let cols = n + 1;
    let mut dp = vec![0_u32; (m + 1) * cols];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i * cols + j] = if old[i] == new[j] {
                dp[(i + 1) * cols + j + 1] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < m && j < n {
        if old[i] == new[j] {
            out.push(DiffLine::Same(old[i].to_owned()));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * cols + j] >= dp[i * cols + j + 1] {
            out.push(DiffLine::Removed(old[i].to_owned()));
            i += 1;
        } else {
            out.push(DiffLine::Added(new[j].to_owned()));
            j += 1;
        }
    }
    out.extend(old[i..].iter().map(|&l| DiffLine::Removed(l.to_owned())));
    out.extend(new[j..].iter().map(|&l| DiffLine::Added(l.to_owned())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_input_falls_back_to_whole_file_diff() {
        let diff = line_diff(&"old\n".repeat(MAX_LCS_LINES + 1), "new\nnew\n");
        assert_eq!(diff.len(), MAX_LCS_LINES + 3);
        let (rem, add) = diff.split_at(MAX_LCS_LINES + 1);
        assert!(rem.iter().all(|l| matches!(l, DiffLine::Removed(_))));
        assert!(add.iter().all(|l| matches!(l, DiffLine::Added(_))));
    }
}
