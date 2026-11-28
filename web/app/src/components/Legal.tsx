import { useParams } from 'react-router';

export function Legal() {
  const { doc } = useParams();
  const title = doc === 'privacy' ? 'Privacy policy' : 'Terms of service';
  return (
    <section>
      <h1>{title}</h1>
      <p className="lead">Draft placeholder. The final text is pending legal review (policy version 2026-11-01).</p>
    </section>
  );
}
