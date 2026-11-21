(input) => {
  if (input.phase === "select") {
    const exact = input.rows.filter(row => row.title === input.query);
    if (exact.length === 1) return {read: exact[0].id};
    return {status: exact.length ? "ambiguous" : "missing"};
  }
  const {title, slides} = input.detail;
  return {title, slides};
}
